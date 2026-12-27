use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use tempfile::TempDir;
use zbus::{
    Connection,
    connection::Builder,
    message::Header,
    object_server::SignalEmitter,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

use super::*;

const MOCK_DEST: &str = "org.hexmoss.Pulse.TestPortal";
const ACTIVATABLE_DEST: &str = "org.hexmoss.Pulse.ActivatablePortal";
const ACTIVATED_PORTAL_ENV: &str = "PULSE_TEST_ACTIVATED_PORTAL";
const WAIT: Duration = Duration::from_secs(5);

struct PrivateBus {
    child: Child,
    address: String,
    _dir: Option<TempDir>,
}

impl PrivateBus {
    fn start() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args([
                "--session",
                "--nofork",
                "--nopidfile",
                "--print-address=1",
                "--address=unix:tmpdir=/tmp",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon starts");
        let address = read_bus_address(&mut child);
        Self {
            child,
            address,
            _dir: None,
        }
    }

    fn start_with_service(service_name: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new().expect("tempdir for private bus config");
        let service_dir = dir.path().join("services");
        fs::create_dir_all(&service_dir).expect("creates service dir");
        let exe = std::env::current_exe().expect("current test binary path");
        let launcher = dir.path().join("launch-portal.sh");
        fs::write(
            &launcher,
            format!(
                "#!/bin/sh\nexport {ACTIVATED_PORTAL_ENV}={service_name}\nexec \"{}\" --exact global_shortcuts::tests::activatable_portal_service_helper --nocapture >/dev/null 2>&1\n",
                exe.display()
            ),
        )
        .expect("writes portal launcher script");
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755))
            .expect("marks portal launcher executable");
        let service_file = service_dir.join(format!("{service_name}.service"));
        fs::write(
            &service_file,
            format!(
                "[D-BUS Service]\nName={service_name}\nExec={}\n",
                launcher.display()
            ),
        )
        .expect("writes D-Bus service file");
        let config_path = dir.path().join("dbus.conf");
        let config = format!(
            "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
             \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n\
             <busconfig>\n\
               <type>session</type>\n\
               <listen>unix:tmpdir=/tmp</listen>\n\
               <servicedir>{}</servicedir>\n\
               <policy context=\"default\">\n\
                 <allow send_destination=\"*\" eavesdrop=\"true\"/>\n\
                 <allow eavesdrop=\"true\"/>\n\
                 <allow own=\"*\"/>\n\
               </policy>\n\
             </busconfig>\n",
            service_dir.display()
        );
        fs::write(&config_path, config).expect("writes dbus-daemon config");
        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config_path.display()))
            .args(["--nofork", "--nopidfile", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon with service dir starts");
        let address = read_bus_address(&mut child);
        Self {
            child,
            address,
            _dir: Some(dir),
        }
    }

    async fn connect(&self) -> Connection {
        Builder::address(self.address.as_str())
            .expect("valid bus address")
            .build()
            .await
            .expect("connects to private bus")
    }
}

fn read_bus_address(child: &mut Child) -> String {
    let stdout = child.stdout.take().expect("dbus-daemon stdout");
    let mut reader = BufReader::new(stdout);
    let mut address = String::new();
    reader
        .read_line(&mut address)
        .expect("reads dbus-daemon address");
    address.trim().to_owned()
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
struct RecordedCalls {
    registered_app_id: Option<String>,
    registered_before_portal_call: bool,
    portal_method_called: bool,
    bound_shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
    configure_calls: Vec<(String, String)>,
    session_closed: bool,
    session_path: Option<String>,
}

struct MockRegistry {
    fail_register: bool,
    recorded: Arc<Mutex<RecordedCalls>>,
}

#[zbus::interface(name = "org.freedesktop.host.portal.Registry")]
impl MockRegistry {
    #[expect(
        clippy::needless_pass_by_value,
        reason = "zbus::interface deserializes D-Bus arguments by value"
    )]
    fn register(
        &self,
        app_id: String,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<()> {
        let _ = options;
        let mut guard = self.recorded.lock().expect("recorded calls lock");
        guard.registered_before_portal_call = !guard.portal_method_called;
        if self.fail_register {
            return Err(zbus::fdo::Error::Failed("app info not found".to_owned()));
        }
        guard.registered_app_id = Some(app_id);
        Ok(())
    }
}

struct MockPortal {
    version: u32,
    bind_response_code: u32,
    hold_create_response: bool,
    custom_request_path: Option<String>,
    configure_fails: bool,
    require_registered_app_id: bool,
    bus: Connection,
    recorded: Arc<Mutex<RecordedCalls>>,
}

#[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts")]
impl MockPortal {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        self.version
    }

    async fn create_session(
        &self,
        #[zbus(header)] header: Header<'_>,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        {
            let mut guard = self.recorded.lock().expect("recorded calls lock");
            guard.portal_method_called = true;
            if self.require_registered_app_id
                && guard.registered_app_id.as_deref() != Some(crate::ID)
            {
                return Err(zbus::fdo::Error::Failed("An app id is required".to_owned()));
            }
        }
        let sender = sanitized_sender(&header);
        let handle_token = option_str(&options, "handle_token").unwrap_or_else(|| "req".to_owned());
        let session_token =
            option_str(&options, "session_handle_token").unwrap_or_else(|| "sess".to_owned());
        let req_path = self
            .custom_request_path
            .clone()
            .unwrap_or_else(|| format!("{PORTAL_PATH}/request/{sender}/{handle_token}"));
        let sess_path = format!("{PORTAL_PATH}/session/{sender}/{session_token}");
        self.recorded.lock().unwrap().session_path = Some(sess_path.clone());

        let session_obj = MockSession {
            recorded: Arc::clone(&self.recorded),
        };
        self.bus
            .object_server()
            .at(sess_path.as_str(), session_obj)
            .await
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;

        if self.custom_request_path.is_some() {
            let mut results: HashMap<String, Value<'_>> = HashMap::new();
            results.insert("session_handle".to_owned(), Value::from(sess_path));
            let _ = self
                .bus
                .emit_signal(
                    None::<&str>,
                    req_path.as_str(),
                    REQUEST_IFACE,
                    "Response",
                    &(0_u32, results),
                )
                .await;
        } else if !self.hold_create_response {
            let bus = self.bus.clone();
            let req_for_signal = req_path.clone();
            let sess_for_signal = sess_path.clone();
            self.bus
                .executor()
                .spawn(
                    async move {
                        let mut results: HashMap<String, Value<'_>> = HashMap::new();
                        results.insert("session_handle".to_owned(), Value::from(sess_for_signal));
                        let _ = bus
                            .emit_signal(
                                None::<&str>,
                                req_for_signal.as_str(),
                                REQUEST_IFACE,
                                "Response",
                                &(0_u32, results),
                            )
                            .await;
                    },
                    "mock-create-session-response",
                )
                .detach();
        }

        OwnedObjectPath::try_from(req_path).map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "zbus::interface deserializes D-Bus arguments by value"
    )]
    fn bind_shortcuts(
        &self,
        #[zbus(header)] header: Header<'_>,
        session_handle: ObjectPath<'_>,
        shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
        parent_window: String,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let _ = (session_handle, parent_window);
        let sender = sanitized_sender(&header);
        let handle_token =
            option_str(&options, "handle_token").unwrap_or_else(|| "bind".to_owned());
        let req_path = format!("{PORTAL_PATH}/request/{sender}/{handle_token}");
        self.recorded.lock().unwrap().bound_shortcuts = shortcuts
            .iter()
            .map(|(id, map)| {
                let cloned: HashMap<String, OwnedValue> = map
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.try_clone().ok()?)))
                    .collect();
                (id.clone(), cloned)
            })
            .collect();

        let described: Vec<(String, HashMap<String, Value<'static>>)> = shortcuts
            .iter()
            .map(|(id, map)| {
                let desc = option_str(map, "description").unwrap_or_default();
                let mut out = HashMap::new();
                out.insert("description".to_owned(), Value::from(desc));
                out.insert("trigger_description".to_owned(), Value::from(String::new()));
                (id.clone(), out)
            })
            .collect();

        let code = self.bind_response_code;
        let bus = self.bus.clone();
        let req_for_signal = req_path.clone();
        self.bus
            .executor()
            .spawn(
                async move {
                    let mut results: HashMap<String, Value<'_>> = HashMap::new();
                    if code == 0 {
                        results.insert("shortcuts".to_owned(), Value::from(described));
                    }
                    let _ = bus
                        .emit_signal(
                            None::<&str>,
                            req_for_signal.as_str(),
                            REQUEST_IFACE,
                            "Response",
                            &(code, results),
                        )
                        .await;
                },
                "mock-bind-shortcuts-response",
            )
            .detach();

        OwnedObjectPath::try_from(req_path).map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "zbus::interface deserializes D-Bus arguments by value"
    )]
    fn configure_shortcuts(
        &self,
        session_handle: ObjectPath<'_>,
        parent_window: String,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<()> {
        let _ = options;
        self.recorded
            .lock()
            .unwrap()
            .configure_calls
            .push((session_handle.to_string(), parent_window));
        if self.configure_fails {
            return Err(zbus::fdo::Error::Failed("denied".to_owned()));
        }
        Ok(())
    }

    #[zbus(signal)]
    async fn activated(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcut_id: &str,
        timestamp: u64,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn deactivated(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcut_id: &str,
        timestamp: u64,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn shortcuts_changed(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcuts: Vec<(String, HashMap<String, Value<'_>>)>,
    ) -> zbus::Result<()>;
}

struct MockSession {
    recorded: Arc<Mutex<RecordedCalls>>,
}

#[zbus::interface(name = "org.freedesktop.portal.Session")]
impl MockSession {
    fn close(&self) {
        self.recorded.lock().unwrap().session_closed = true;
    }
}

fn sanitized_sender(header: &Header<'_>) -> String {
    header
        .sender()
        .map(|s| s.as_str().trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default()
}

fn option_str(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    map.get(key).and_then(value_as_string)
}

fn start_mock_portal(
    daemon: &PrivateBus,
    version: u32,
    recorded: &Arc<Mutex<RecordedCalls>>,
) -> (Connection, Connection) {
    start_custom_mock_portal(daemon, version, recorded, false, None)
}

fn start_custom_mock_portal(
    daemon: &PrivateBus,
    version: u32,
    recorded: &Arc<Mutex<RecordedCalls>>,
    hold_create_response: bool,
    custom_request_path: Option<String>,
) -> (Connection, Connection) {
    zbus::block_on(async {
        let server_bus = daemon.connect().await;
        server_bus
            .object_server()
            .at(
                PORTAL_PATH,
                MockPortal {
                    version,
                    bind_response_code: 0,
                    hold_create_response,
                    custom_request_path,
                    configure_fails: false,
                    require_registered_app_id: false,
                    bus: server_bus.clone(),
                    recorded: Arc::clone(recorded),
                },
            )
            .await
            .expect("registers mock portal");
        server_bus
            .request_name(MOCK_DEST)
            .await
            .expect("claims mock portal name");
        let client_bus = daemon.connect().await;
        (server_bus, client_bus)
    })
}

fn assert_empty_default_triggers(recorded: &Arc<Mutex<RecordedCalls>>) -> String {
    let guard = recorded.lock().unwrap();
    let ids: Vec<&str> = guard
        .bound_shortcuts
        .iter()
        .map(|(id, _)| id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "play",
            "pause",
            "stop",
            "previous",
            "next",
            "stop-after-current"
        ]
    );
    for (id, props) in &guard.bound_shortcuts {
        assert!(
            !option_str(props, "description")
                .unwrap_or_default()
                .is_empty(),
            "missing description for {id}"
        );
        assert!(
            !props.contains_key("preferred_trigger"),
            "shortcut {id} must not pre-bind a preferred_trigger"
        );
    }
    guard.session_path.clone().expect("session path recorded")
}

fn emit_v2_test_signals(server_bus: &Connection, session_path: &str) {
    zbus::block_on(async {
        let iface = server_bus
            .object_server()
            .interface::<_, MockPortal>(PORTAL_PATH)
            .await
            .expect("mock portal interface");
        let emitter = iface.signal_emitter();
        let sess = ObjectPath::try_from(session_path).unwrap();
        MockPortal::activated(
            emitter,
            sess.clone(),
            "stop-after-current",
            42,
            HashMap::new(),
        )
        .await
        .expect("emit Activated");
        MockPortal::deactivated(
            emitter,
            sess.clone(),
            "stop-after-current",
            43,
            HashMap::new(),
        )
        .await
        .expect("emit Deactivated");
        let mut updated_props = HashMap::new();
        updated_props.insert("description".to_owned(), Value::from("Play"));
        updated_props.insert("trigger_description".to_owned(), Value::from("Ctrl+Alt+P"));
        MockPortal::shortcuts_changed(emitter, sess, vec![("play".to_owned(), updated_props)])
            .await
            .expect("emit ShortcutsChanged");
    });
}

#[test]
fn v2_portal_binds_empty_defaults_dispatches_signals_and_configures() {
    let daemon = PrivateBus::start();
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let (server_bus, client_bus) = start_mock_portal(&daemon, 2, &recorded);

    let service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    let ready = rx.recv_timeout(WAIT).expect("receives Ready event");
    assert!(matches!(
        &ready,
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            shortcuts
        } if shortcuts.len() == 6
    ));

    let session_path = assert_empty_default_triggers(&recorded);
    emit_v2_test_signals(&server_bus, &session_path);

    assert_eq!(
        rx.recv_timeout(WAIT).expect("Activated"),
        GlobalShortcutsEvent::Activated(ShortcutAction::StopAfterCurrent)
    );
    assert_eq!(
        rx.recv_timeout(WAIT).expect("Deactivated"),
        GlobalShortcutsEvent::Deactivated(ShortcutAction::StopAfterCurrent)
    );
    assert_eq!(
        rx.recv_timeout(WAIT).expect("ShortcutsChanged"),
        GlobalShortcutsEvent::ShortcutsChanged(vec![BoundShortcut {
            action: ShortcutAction::Play,
            description: "Play".to_owned(),
            trigger_description: "Ctrl+Alt+P".to_owned(),
        }])
    );

    service.configure("wayland:test-handle".to_owned());
    let deadline = std::time::Instant::now() + WAIT;
    while recorded.lock().unwrap().configure_calls.is_empty()
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(
        recorded.lock().unwrap().configure_calls,
        vec![(session_path, "wayland:test-handle".to_owned())]
    );

    drop(service);
    let deadline = std::time::Instant::now() + WAIT;
    while !recorded.lock().unwrap().session_closed && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(recorded.lock().unwrap().session_closed);
}

#[test]
fn v1_portal_still_dispatches_signals_and_skips_configure_shortcuts() {
    let daemon = PrivateBus::start();
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let (server_bus, client_bus) = start_mock_portal(&daemon, 1, &recorded);

    let service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    let ready = rx.recv_timeout(WAIT).expect("receives Ready");
    assert!(matches!(
        ready,
        GlobalShortcutsEvent::Ready {
            portal_version: 1,
            ..
        }
    ));

    service.configure(String::new());
    let session_path = recorded
        .lock()
        .unwrap()
        .session_path
        .clone()
        .expect("session path");
    zbus::block_on(async {
        let iface = server_bus
            .object_server()
            .interface::<_, MockPortal>(PORTAL_PATH)
            .await
            .expect("mock portal interface");
        let sess = ObjectPath::try_from(session_path.as_str()).unwrap();
        MockPortal::activated(iface.signal_emitter(), sess, "next", 10, HashMap::new())
            .await
            .expect("emit Activated");
    });
    assert_eq!(
        rx.recv_timeout(WAIT).expect("Activated"),
        GlobalShortcutsEvent::Activated(ShortcutAction::Next)
    );
    assert_eq!(recorded.lock().unwrap().configure_calls, Vec::new());
    drop(service);
}

#[test]
fn missing_portal_reports_unavailable_cleanly() {
    let daemon = PrivateBus::start();
    let (tx, rx) = mpsc::channel();
    let client_bus = zbus::block_on(daemon.connect());

    let _service = GlobalShortcutsService::start_on_connection(
        client_bus,
        "org.hexmoss.Pulse.AbsentPortal".to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    assert_eq!(
        rx.recv_timeout(WAIT).expect("Unavailable"),
        GlobalShortcutsEvent::Unavailable
    );
}

#[test]
fn portal_exit_during_create_session_and_active_emits_unavailable() {
    let quick = Duration::from_millis(800);

    // Case 1: portal exits while CreateSession is pending without emitting Response.
    let daemon = PrivateBus::start();
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let (server_bus, client_bus) = start_custom_mock_portal(&daemon, 2, &recorded, true, None);
    let service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );
    let deadline = std::time::Instant::now() + WAIT;
    while recorded.lock().unwrap().session_path.is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        recorded.lock().unwrap().session_path.is_some(),
        "CreateSession must reach mock portal"
    );
    zbus::block_on(server_bus.close()).expect("close mock portal bus");
    assert_eq!(
        rx.recv_timeout(quick)
            .expect("Unavailable after portal exit during CreateSession"),
        GlobalShortcutsEvent::Unavailable
    );
    drop(service);

    // Case 2: portal exits after Ready during active playback.
    {
        let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
        let (tx, rx) = mpsc::channel();
        let (server_bus, client_bus) = start_mock_portal(&daemon, 2, &recorded);
        let _service = GlobalShortcutsService::start_on_connection(
            client_bus,
            MOCK_DEST.to_owned(),
            move |event| {
                let _ = tx.send(event);
            },
        );
        assert!(matches!(
            rx.recv_timeout(WAIT).expect("receives Ready"),
            GlobalShortcutsEvent::Ready { .. }
        ));
        zbus::block_on(server_bus.close()).expect("close mock portal bus");
        assert_eq!(
            rx.recv_timeout(quick)
                .expect("Unavailable after portal exit while active"),
            GlobalShortcutsEvent::Unavailable
        );
    }
}

#[test]
fn non_default_request_path_receives_immediate_response() {
    let daemon = PrivateBus::start();
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let custom_path = format!("{PORTAL_PATH}/request/custom/immediate");
    let (_server_bus, client_bus) =
        start_custom_mock_portal(&daemon, 2, &recorded, false, Some(custom_path));

    let _service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    let ready = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("Ready with custom request path");
    assert!(matches!(
        ready,
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));
}

#[test]
fn owner_lost_ignores_stale_prior_owner_transitions() {
    let signal = |name: &str, old_owner: &str, new_owner: &str| {
        Message::signal(
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameOwnerChanged",
        )
        .expect("signal builder")
        .build(&(name, old_owner, new_owner))
        .expect("NameOwnerChanged message")
    };

    // Stale transitions queued before probe_portal resolved :1.20 must not tear down :1.20.
    let stale_release = signal(MOCK_DEST, ":1.10", "");
    let current_acquire = signal(MOCK_DEST, "", ":1.20");
    assert!(!owner_lost_in_message(&stale_release, MOCK_DEST, ":1.20"));
    assert!(!owner_lost_in_message(&current_acquire, MOCK_DEST, ":1.20"));

    // Losing or replacing the active owner :1.20 must report loss.
    let active_release = signal(MOCK_DEST, ":1.20", "");
    let active_replaced = signal(MOCK_DEST, ":1.20", ":1.30");
    let other_name = signal("org.example.Other", ":1.20", "");
    assert!(owner_lost_in_message(&active_release, MOCK_DEST, ":1.20"));
    assert!(owner_lost_in_message(&active_replaced, MOCK_DEST, ":1.20"));
    assert!(!owner_lost_in_message(&other_name, MOCK_DEST, ":1.20"));
}

#[test]
fn configure_shortcuts_failure_emits_configure_failed_event() {
    let daemon = PrivateBus::start();
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let (_server_bus, client_bus) = zbus::block_on(async {
        let server_bus = daemon.connect().await;
        server_bus
            .object_server()
            .at(
                PORTAL_PATH,
                MockPortal {
                    version: 2,
                    bind_response_code: 0,
                    hold_create_response: false,
                    custom_request_path: None,
                    configure_fails: true,
                    require_registered_app_id: false,
                    bus: server_bus.clone(),
                    recorded: Arc::clone(&recorded),
                },
            )
            .await
            .expect("registers mock portal");
        server_bus
            .request_name(MOCK_DEST)
            .await
            .expect("claims mock portal name");
        let client_bus = daemon.connect().await;
        (server_bus, client_bus)
    });

    let service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    assert!(matches!(
        rx.recv_timeout(WAIT).expect("receives Ready"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));

    service.configure("wayland:test".to_owned());
    let event = rx
        .recv_timeout(Duration::from_millis(500))
        .expect("ConfigureFailed event emitted");
    assert!(
        matches!(event, GlobalShortcutsEvent::ConfigureFailed(ref msg) if msg.contains("denied")),
        "expected ConfigureFailed with error text, got {event:?}"
    );
    drop(service);
}

#[test]
fn activatable_portal_service_helper() {
    let Ok(service_name) = std::env::var(ACTIVATED_PORTAL_ENV) else {
        return;
    };
    let address = std::env::var("DBUS_STARTER_ADDRESS")
        .or_else(|_| std::env::var("DBUS_SESSION_BUS_ADDRESS"))
        .expect("dbus-daemon provides DBUS_STARTER_ADDRESS for activated services");
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    zbus::block_on(async {
        let bus = Builder::address(address.as_str())
            .expect("valid starter bus address")
            .build()
            .await
            .expect("activated helper connects to private session bus");
        bus.object_server()
            .at(
                PORTAL_PATH,
                MockPortal {
                    version: 2,
                    bind_response_code: 0,
                    hold_create_response: false,
                    custom_request_path: None,
                    configure_fails: false,
                    require_registered_app_id: false,
                    bus: bus.clone(),
                    recorded,
                },
            )
            .await
            .expect("activated helper registers MockPortal");
        bus.request_name(service_name.as_str())
            .await
            .expect("activated helper claims service name");
        let mut messages = MessageStream::from(&bus);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if next_message(&mut messages).await.is_none() {
                break;
            }
        }
    });
}

#[test]
fn probe_portal_activates_unstarted_dbus_service() {
    let daemon = PrivateBus::start_with_service(ACTIVATABLE_DEST);
    let client_bus = zbus::block_on(daemon.connect());

    let probed = zbus::block_on(probe_portal(&client_bus, ACTIVATABLE_DEST));
    let (owner, version) = probed.expect("probe_portal activates unstarted portal service");
    assert!(
        owner.starts_with(':'),
        "expected unique bus name, got {owner}"
    );
    assert_eq!(version, 2);
}

#[test]
fn unstarted_portal_service_activates_and_reaches_ready() {
    let daemon = PrivateBus::start_with_service(ACTIVATABLE_DEST);
    let (tx, rx) = mpsc::channel();
    let client_bus = zbus::block_on(daemon.connect());

    let _service = GlobalShortcutsService::start_on_connection(
        client_bus,
        ACTIVATABLE_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    assert!(matches!(
        rx.recv_timeout(WAIT).expect("Ready after D-Bus activation"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));
}

fn start_registry_mock_portal(
    daemon: &PrivateBus,
    recorded: &Arc<Mutex<RecordedCalls>>,
    fail_register: bool,
    require_registered_app_id: bool,
) -> (Connection, Connection) {
    zbus::block_on(async {
        let server_bus = daemon.connect().await;
        server_bus
            .object_server()
            .at(
                PORTAL_PATH,
                MockRegistry {
                    fail_register,
                    recorded: Arc::clone(recorded),
                },
            )
            .await
            .expect("registers mock host registry");
        server_bus
            .object_server()
            .at(
                PORTAL_PATH,
                MockPortal {
                    version: 2,
                    bind_response_code: 0,
                    hold_create_response: false,
                    custom_request_path: None,
                    configure_fails: false,
                    require_registered_app_id,
                    bus: server_bus.clone(),
                    recorded: Arc::clone(recorded),
                },
            )
            .await
            .expect("registers mock portal");
        server_bus
            .request_name(MOCK_DEST)
            .await
            .expect("claims mock portal name");
        let client_bus = daemon.connect().await;
        (server_bus, client_bus)
    })
}

#[test]
fn registers_host_app_id_before_create_session() {
    let daemon = PrivateBus::start();
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let (_server_bus, client_bus) = start_registry_mock_portal(&daemon, &recorded, false, true);

    let _service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    assert!(matches!(
        rx.recv_timeout(WAIT)
            .expect("Ready after host app registration"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));
    let guard = recorded.lock().expect("recorded calls lock");
    assert_eq!(guard.registered_app_id.as_deref(), Some(crate::ID));
    assert!(
        guard.registered_before_portal_call,
        "Registry.Register must run before CreateSession"
    );
}

#[test]
fn registry_register_failure_still_completes_when_portal_allows_session() {
    let daemon = PrivateBus::start();
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let (_server_bus, client_bus) = start_registry_mock_portal(&daemon, &recorded, true, false);

    let _service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    assert!(matches!(
        rx.recv_timeout(WAIT)
            .expect("Ready despite Registry.Register failure"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));
}

#[test]
fn create_session_error_emits_unavailable() {
    let daemon = PrivateBus::start();
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let (_server_bus, client_bus) = start_registry_mock_portal(&daemon, &recorded, true, true);

    let _service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    assert_eq!(
        rx.recv_timeout(WAIT)
            .expect("Unavailable on CreateSession error"),
        GlobalShortcutsEvent::Unavailable
    );
}

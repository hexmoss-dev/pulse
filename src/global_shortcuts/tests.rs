use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::Duration,
};

use tempfile::TempDir;
use zbus::{
    Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant, connection::Builder,
    message::Header, object_server::SignalEmitter,
};

use super::{protocol::*, *};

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
    bound_shortcuts: Vec<(String, HashMap<String, OwnedVariant>)>,
    bind_sessions: Vec<String>,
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
        options: HashMap<String, OwnedVariant>,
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
    bind_response_code: Arc<AtomicU32>,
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
        options: HashMap<String, OwnedVariant>,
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
            let mut results: HashMap<String, Variant<'_>> = HashMap::new();
            results.insert("session_handle".to_owned(), Variant::from(sess_path));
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
            meridian_loop::bus::spawn(async move {
                let mut results: HashMap<String, Variant<'_>> = HashMap::new();
                results.insert("session_handle".to_owned(), Variant::from(sess_for_signal));
                let _ = bus
                    .emit_signal(
                        None::<&str>,
                        req_for_signal.as_str(),
                        REQUEST_IFACE,
                        "Response",
                        &(0_u32, results),
                    )
                    .await;
            })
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
        shortcuts: Vec<(String, HashMap<String, OwnedVariant>)>,
        parent_window: String,
        options: HashMap<String, OwnedVariant>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let _ = parent_window;
        let sender = sanitized_sender(&header);
        let handle_token =
            option_str(&options, "handle_token").unwrap_or_else(|| "bind".to_owned());
        let req_path = format!("{PORTAL_PATH}/request/{sender}/{handle_token}");
        {
            let mut guard = self.recorded.lock().unwrap();
            guard.bind_sessions.push(session_handle.to_string());
            guard.bound_shortcuts = shortcuts
                .iter()
                .map(|(id, map)| {
                    let cloned: HashMap<String, OwnedVariant> = map
                        .iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.try_clone().ok()?)))
                        .collect();
                    (id.clone(), cloned)
                })
                .collect();
        }

        let described: Vec<(String, HashMap<String, Variant<'static>>)> = shortcuts
            .iter()
            .map(|(id, map)| {
                let desc = option_str(map, "description").unwrap_or_default();
                let mut out = HashMap::new();
                out.insert("description".to_owned(), Variant::from(desc));
                out.insert(
                    "trigger_description".to_owned(),
                    Variant::from(String::new()),
                );
                (id.clone(), out)
            })
            .collect();

        let code = self.bind_response_code.load(Ordering::Acquire);
        let bus = self.bus.clone();
        let req_for_signal = req_path.clone();
        meridian_loop::bus::spawn(async move {
            let mut results: HashMap<String, Variant<'_>> = HashMap::new();
            if code == 0 {
                results.insert("shortcuts".to_owned(), Variant::from(described));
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
        })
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
        options: HashMap<String, OwnedVariant>,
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
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn deactivated(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcut_id: &str,
        timestamp: u64,
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn shortcuts_changed(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcuts: Vec<(String, HashMap<String, Variant<'_>>)>,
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

fn option_str(map: &HashMap<String, OwnedVariant>, key: &str) -> Option<String> {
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
                    bind_response_code: Arc::new(AtomicU32::new(0)),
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
            "previous",
            "play",
            "pause",
            "stop",
            "next",
            "stop-after-current",
            "seek-forward",
            "seek-backward",
            "volume-up",
            "volume-down",
        ]
    );
    let descriptions: Vec<String> = guard
        .bound_shortcuts
        .iter()
        .map(|(_, props)| option_str(props, "description").unwrap_or_default())
        .collect();
    assert_eq!(
        descriptions,
        [
            "Previous Track",
            "Play / Restart",
            "Pause / Unpause",
            "Stop",
            "Next Track",
            "Stop After Current Track",
            "Seek Forward",
            "Seek Backward",
            "Volume Up",
            "Volume Down",
        ]
    );
    for (id, props) in &guard.bound_shortcuts {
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
        updated_props.insert("description".to_owned(), Variant::from("Play"));
        updated_props.insert(
            "trigger_description".to_owned(),
            Variant::from("Ctrl+Alt+P"),
        );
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
        } if shortcuts.len() == 10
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
                    bind_response_code: Arc::new(AtomicU32::new(0)),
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
            .build()
            .await
            .expect("activated helper connects to private session bus");
        bus.object_server()
            .at(
                PORTAL_PATH,
                MockPortal {
                    version: 2,
                    bind_response_code: Arc::new(AtomicU32::new(0)),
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
                    bind_response_code: Arc::new(AtomicU32::new(0)),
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

#[test]
fn portal_restart_re_registers_host_app_and_reconnects() {
    let daemon = PrivateBus::start();
    let recorded1 = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let (server_bus1, client_bus) = start_registry_mock_portal(&daemon, &recorded1, false, true);

    let service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    assert!(matches!(
        rx.recv_timeout(WAIT).expect("initial Ready"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));

    // Closing the first portal emits Unavailable.
    zbus::block_on(server_bus1.close()).expect("close first mock portal");
    assert_eq!(
        rx.recv_timeout(WAIT).expect("Unavailable on portal exit"),
        GlobalShortcutsEvent::Unavailable
    );

    // Starting a new portal on the same name triggers re-registration and reconnect.
    let recorded2 = Arc::new(Mutex::new(RecordedCalls::default()));
    let (server_bus2, _extra) = start_registry_mock_portal(&daemon, &recorded2, false, true);
    assert!(matches!(
        rx.recv_timeout(WAIT).expect("Ready after portal restart"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));
    let guard2 = recorded2.lock().expect("recorded2 lock");
    assert_eq!(guard2.registered_app_id.as_deref(), Some(crate::ID));
    let session_path2 = guard2
        .session_path
        .clone()
        .expect("reconnected session path");
    drop(guard2);

    zbus::block_on(async {
        let iface = server_bus2
            .object_server()
            .interface::<_, MockPortal>(PORTAL_PATH)
            .await
            .expect("second mock portal interface");
        let sess = ObjectPath::try_from(session_path2.as_str()).unwrap();
        MockPortal::activated(iface.signal_emitter(), sess, "pause", 99, HashMap::new())
            .await
            .expect("emit Activated from restarted portal");
    });
    assert_eq!(
        rx.recv_timeout(WAIT)
            .expect("Activated from restarted portal"),
        GlobalShortcutsEvent::Activated(ShortcutAction::Pause)
    );
    drop(service);
}

#[test]
fn late_starting_portal_connects_when_name_appears() {
    let daemon = PrivateBus::start();
    let (tx, rx) = mpsc::channel();
    let client_bus = zbus::block_on(daemon.connect());

    let service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    assert_eq!(
        rx.recv_timeout(WAIT).expect("initial Unavailable"),
        GlobalShortcutsEvent::Unavailable
    );

    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (_server_bus, _extra) = start_mock_portal(&daemon, 2, &recorded);
    assert!(matches!(
        rx.recv_timeout(WAIT).expect("Ready once portal starts"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));
    drop(service);
}

#[test]
fn session_closed_signal_emits_unavailable() {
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

    assert!(matches!(
        rx.recv_timeout(WAIT).expect("initial Ready"),
        GlobalShortcutsEvent::Ready { .. }
    ));
    let session_path = recorded
        .lock()
        .unwrap()
        .session_path
        .clone()
        .expect("session path");
    zbus::block_on(async {
        let details: HashMap<&str, Variant<'_>> = HashMap::new();
        server_bus
            .emit_signal(
                None::<&str>,
                session_path.as_str(),
                SESSION_IFACE,
                "Closed",
                &(details,),
            )
            .await
            .expect("emit Session.Closed");
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(800))
            .expect("Unavailable after Session.Closed"),
        GlobalShortcutsEvent::Unavailable
    );
    drop(service);
}

fn start_declining_mock_portal(
    daemon: &PrivateBus,
    version: u32,
    recorded: &Arc<Mutex<RecordedCalls>>,
) -> (Connection, Connection, Arc<AtomicU32>) {
    let bind_code = Arc::new(AtomicU32::new(1));
    let (server_bus, client_bus) = zbus::block_on(async {
        let server_bus = daemon.connect().await;
        server_bus
            .object_server()
            .at(
                PORTAL_PATH,
                MockPortal {
                    version,
                    bind_response_code: Arc::clone(&bind_code),
                    hold_create_response: false,
                    custom_request_path: None,
                    configure_fails: false,
                    require_registered_app_id: false,
                    bus: server_bus.clone(),
                    recorded: Arc::clone(recorded),
                },
            )
            .await
            .expect("registers declining mock portal");
        server_bus
            .request_name(MOCK_DEST)
            .await
            .expect("claims mock portal name");
        let client_bus = daemon.connect().await;
        (server_bus, client_bus)
    });
    (server_bus, client_bus, bind_code)
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    pred()
}

struct DeclinedHarness {
    daemon: PrivateBus,
    server_bus: Connection,
    service: GlobalShortcutsService,
    rx: mpsc::Receiver<GlobalShortcutsEvent>,
    recorded: Arc<Mutex<RecordedCalls>>,
    bind_code: Arc<AtomicU32>,
    session_path: String,
}

fn start_declined_service(version: u32) -> DeclinedHarness {
    let daemon = PrivateBus::start();
    let recorded = Arc::new(Mutex::new(RecordedCalls::default()));
    let (tx, rx) = mpsc::channel();
    let (server_bus, client_bus, bind_code) =
        start_declining_mock_portal(&daemon, version, &recorded);
    let service = GlobalShortcutsService::start_on_connection(
        client_bus,
        MOCK_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );
    assert_eq!(
        rx.recv_timeout(WAIT).expect("initial Declined"),
        GlobalShortcutsEvent::Declined {
            portal_version: version,
        }
    );
    let session_path = recorded
        .lock()
        .unwrap()
        .session_path
        .clone()
        .expect("session path recorded");
    DeclinedHarness {
        daemon,
        server_bus,
        service,
        rx,
        recorded,
        bind_code,
        session_path,
    }
}

fn emit_session_closed(server_bus: &Connection, session_path: &str) {
    zbus::block_on(async {
        let details: HashMap<&str, Variant<'_>> = HashMap::new();
        server_bus
            .emit_signal(
                None::<&str>,
                session_path,
                SESSION_IFACE,
                "Closed",
                &(details,),
            )
            .await
            .expect("emit Session.Closed");
    });
}

#[test]
fn declined_session_stays_open_handles_configure_and_closes_on_drop() {
    let h = start_declined_service(2);
    assert!(
        !h.recorded.lock().unwrap().session_closed,
        "declined BindShortcuts must keep the portal session open"
    );

    h.service.configure("wayland:declined-handle".to_owned());
    assert!(
        wait_until(WAIT, || !h
            .recorded
            .lock()
            .unwrap()
            .configure_calls
            .is_empty()),
        "ConfigureShortcuts must run on an open declined session"
    );
    assert_eq!(
        h.recorded.lock().unwrap().configure_calls,
        vec![(h.session_path.clone(), "wayland:declined-handle".to_owned())]
    );
    assert!(!h.recorded.lock().unwrap().session_closed);

    drop(h.service);
    assert!(
        wait_until(WAIT, || h.recorded.lock().unwrap().session_closed),
        "dropping service must close the open declined session"
    );
}

#[test]
fn declined_retry_bind_succeeds_after_denial_cleared_without_auto_retry() {
    let h = start_declined_service(2);

    // Flipping the portal to allow must not trigger an automatic retry while declined.
    h.bind_code.store(0, Ordering::Release);
    assert!(
        h.rx.recv_timeout(Duration::from_millis(120)).is_err(),
        "must not auto-retry BindShortcuts while declined"
    );
    assert_eq!(h.recorded.lock().unwrap().bind_sessions.len(), 1);

    h.service.retry_bind();
    assert!(matches!(
        h.rx.recv_timeout(WAIT).expect("Ready after retry_bind"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            shortcuts
        } if shortcuts.len() == 10
    ));
    assert_eq!(
        h.recorded.lock().unwrap().bind_sessions,
        vec![h.session_path.clone(), h.session_path.clone()]
    );

    emit_v2_test_signals(&h.server_bus, &h.session_path);
    assert_eq!(
        h.rx.recv_timeout(WAIT).expect("Activated after recovery"),
        GlobalShortcutsEvent::Activated(ShortcutAction::StopAfterCurrent)
    );
}

#[test]
fn declined_retry_bind_stays_declined_when_still_refused() {
    let h = start_declined_service(2);

    h.service.retry_bind();
    assert_eq!(
        h.rx.recv_timeout(WAIT).expect("second Declined"),
        GlobalShortcutsEvent::Declined { portal_version: 2 }
    );
    assert_eq!(
        h.recorded.lock().unwrap().bind_sessions,
        vec![h.session_path.clone(), h.session_path.clone()]
    );
    assert!(!h.recorded.lock().unwrap().session_closed);

    h.service.configure("wayland:after-refusal".to_owned());
    assert!(wait_until(WAIT, || !h
        .recorded
        .lock()
        .unwrap()
        .configure_calls
        .is_empty()));
    assert_eq!(
        h.recorded.lock().unwrap().configure_calls,
        vec![(h.session_path.clone(), "wayland:after-refusal".to_owned())]
    );
}

#[test]
fn declined_session_closed_by_portal_reopens_on_configure_and_retry_bind() {
    let h = start_declined_service(2);
    emit_session_closed(&h.server_bus, &h.session_path);
    assert!(h.rx.recv_timeout(Duration::from_millis(120)).is_err());

    h.service.configure("wayland:reopened".to_owned());
    assert!(wait_until(WAIT, || !h
        .recorded
        .lock()
        .unwrap()
        .configure_calls
        .is_empty()));
    let reopened = h
        .recorded
        .lock()
        .unwrap()
        .session_path
        .clone()
        .expect("reopened session path");
    assert_ne!(reopened, h.session_path);
    assert_eq!(
        h.recorded.lock().unwrap().configure_calls,
        vec![(reopened.clone(), "wayland:reopened".to_owned())]
    );

    h.bind_code.store(0, Ordering::Release);
    h.service.retry_bind();
    assert!(matches!(
        h.rx.recv_timeout(WAIT).expect("Ready after reopened retry"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));
    assert_eq!(
        h.recorded.lock().unwrap().bind_sessions,
        vec![h.session_path.clone(), reopened]
    );
}

#[test]
fn declined_session_closed_direct_retry_creates_new_session_and_portal_restart_reconnects() {
    // Direct RetryBind after Session.Closed creates a fresh session and binds it.
    let h = start_declined_service(2);
    emit_session_closed(&h.server_bus, &h.session_path);
    assert!(h.rx.recv_timeout(Duration::from_millis(120)).is_err());
    h.bind_code.store(0, Ordering::Release);
    h.service.retry_bind();
    assert!(matches!(
        h.rx.recv_timeout(WAIT).expect("Ready from fresh session"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));
    let binds = h.recorded.lock().unwrap().bind_sessions.clone();
    assert_eq!(binds.len(), 2);
    assert_ne!(binds[0], binds[1]);

    // Portal exit and restart while declined emits Unavailable and reconnects to the new owner.
    let h2 = start_declined_service(2);
    zbus::block_on(h2.server_bus.close()).expect("close declined portal");
    assert_eq!(
        h2.rx
            .recv_timeout(WAIT)
            .expect("Unavailable on portal exit"),
        GlobalShortcutsEvent::Unavailable
    );
    let recorded_new = Arc::new(Mutex::new(RecordedCalls::default()));
    let (_new_server, _extra) = start_mock_portal(&h2.daemon, 2, &recorded_new);
    assert!(matches!(
        h2.rx
            .recv_timeout(WAIT)
            .expect("Ready after portal restart"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            ..
        }
    ));
}

#[test]
fn declined_v1_portal_skips_configure_and_recovers_on_retry_bind() {
    let h = start_declined_service(1);
    h.service.configure("wayland:v1-ignored".to_owned());
    h.bind_code.store(0, Ordering::Release);
    h.service.retry_bind();
    assert!(matches!(
        h.rx.recv_timeout(WAIT).expect("Ready on v1 retry_bind"),
        GlobalShortcutsEvent::Ready {
            portal_version: 1,
            ..
        }
    ));
    assert_eq!(h.recorded.lock().unwrap().configure_calls, Vec::new());
}

#[derive(Default)]
struct ImplRecorded {
    app_id: Option<String>,
    session_path: Option<String>,
    bound_shortcuts: Vec<(String, HashMap<String, OwnedVariant>)>,
    configure_calls: Vec<(String, String)>,
}

struct MockImplPortal {
    bind_response_code: Arc<AtomicU32>,
    recorded: Arc<Mutex<ImplRecorded>>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.GlobalShortcuts")]
impl MockImplPortal {
    #[zbus(property, name = "version")]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn version(&self) -> u32 {
        2
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "zbus::interface deserializes D-Bus arguments by value"
    )]
    fn create_session(
        &self,
        handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
        app_id: String,
        options: HashMap<String, OwnedVariant>,
    ) -> (u32, HashMap<String, Variant<'static>>) {
        let _ = (handle, options);
        let mut guard = self.recorded.lock().unwrap();
        guard.app_id = Some(app_id);
        guard.session_path = Some(session_handle.to_string());
        (0, HashMap::new())
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "zbus::interface deserializes D-Bus arguments by value"
    )]
    fn bind_shortcuts(
        &self,
        handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
        shortcuts: Vec<(String, HashMap<String, OwnedVariant>)>,
        parent_window: String,
        options: HashMap<String, OwnedVariant>,
    ) -> (u32, HashMap<String, Variant<'static>>) {
        let _ = (handle, session_handle, parent_window, options);
        let code = self.bind_response_code.load(Ordering::Acquire);
        if code != 0 {
            return (code, HashMap::new());
        }
        self.recorded.lock().unwrap().bound_shortcuts = shortcuts
            .iter()
            .map(|(id, map)| {
                let cloned: HashMap<String, OwnedVariant> = map
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.try_clone().ok()?)))
                    .collect();
                (id.clone(), cloned)
            })
            .collect();
        let described: Vec<(String, HashMap<String, Variant<'static>>)> = shortcuts
            .iter()
            .map(|(id, map)| {
                let desc = option_str(map, "description").unwrap_or_default();
                let mut out = HashMap::new();
                out.insert("description".to_owned(), Variant::from(desc));
                out.insert(
                    "trigger_description".to_owned(),
                    Variant::from(String::new()),
                );
                (id.clone(), out)
            })
            .collect();
        let mut results: HashMap<String, Variant<'static>> = HashMap::new();
        results.insert("shortcuts".to_owned(), Variant::from(described));
        (0, results)
    }

    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn list_shortcuts(
        &self,
        handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
    ) -> (u32, HashMap<String, Variant<'static>>) {
        let _ = (handle, session_handle);
        let empty: Vec<(String, HashMap<String, Variant<'static>>)> = Vec::new();
        let mut results: HashMap<String, Variant<'static>> = HashMap::new();
        results.insert("shortcuts".to_owned(), Variant::from(empty));
        (0, results)
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "zbus::interface deserializes D-Bus arguments by value"
    )]
    fn configure_shortcuts(
        &self,
        session_handle: ObjectPath<'_>,
        parent_window: String,
        options: HashMap<String, OwnedVariant>,
    ) {
        let _ = options;
        self.recorded
            .lock()
            .unwrap()
            .configure_calls
            .push((session_handle.to_string(), parent_window));
    }

    #[zbus(signal)]
    async fn activated(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcut_id: &str,
        timestamp: u64,
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn deactivated(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcut_id: &str,
        timestamp: u64,
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn shortcuts_changed(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcuts: Vec<(String, HashMap<String, Variant<'_>>)>,
    ) -> zbus::Result<()>;
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct RealXdpHarness {
    _tmp: TempDir,
    _daemon: PrivateBus,
    _xdp: ChildGuard,
    backend_bus: Connection,
    client_bus: Connection,
    bind_response_code: Arc<AtomicU32>,
    recorded: Arc<Mutex<ImplRecorded>>,
}

fn start_real_xdg_desktop_portal() -> Option<RealXdpHarness> {
    start_real_xdg_desktop_portal_with_bind_code(0)
}

fn start_real_xdg_desktop_portal_with_bind_code(initial_bind_code: u32) -> Option<RealXdpHarness> {
    use std::os::unix::fs::PermissionsExt;

    const XDP_BIN: &str = "/usr/libexec/xdg-desktop-portal";
    const BACKEND_NAME: &str = "org.hexmoss.Pulse.TestImplPortal";
    if !std::path::Path::new(XDP_BIN).exists() {
        return None;
    }

    let tmp = TempDir::new().expect("tempdir for xdg-desktop-portal");
    let portals_dir = tmp.path().join("portals");
    let apps_dir = tmp.path().join("share/applications");
    let bin_dir = tmp.path().join("bin");
    fs::create_dir_all(&portals_dir).unwrap();
    fs::create_dir_all(&apps_dir).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();

    fs::write(
        portals_dir.join("mock.portal"),
        format!(
            "[portal]\nDBusName={BACKEND_NAME}\n\
             Interfaces=org.freedesktop.impl.portal.GlobalShortcuts;\n"
        ),
    )
    .unwrap();
    fs::write(
        portals_dir.join("pulsetest-portals.conf"),
        "[preferred]\ndefault=mock\n",
    )
    .unwrap();
    let desktop_src =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/org.hexmoss.Pulse.desktop");
    fs::copy(desktop_src, apps_dir.join("org.hexmoss.Pulse.desktop")).unwrap();
    let pulse_bin = bin_dir.join("pulse");
    fs::write(&pulse_bin, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&pulse_bin, fs::Permissions::from_mode(0o755)).unwrap();

    let daemon = PrivateBus::start();
    let bind_response_code = Arc::new(AtomicU32::new(initial_bind_code));
    let recorded = Arc::new(Mutex::new(ImplRecorded::default()));
    let (backend_bus, client_bus) = zbus::block_on(async {
        let backend = daemon.connect().await;
        backend
            .object_server()
            .at(
                PORTAL_PATH,
                MockImplPortal {
                    bind_response_code: Arc::clone(&bind_response_code),
                    recorded: Arc::clone(&recorded),
                },
            )
            .await
            .expect("register impl portal");
        backend
            .request_name(BACKEND_NAME)
            .await
            .expect("claim impl portal name");
        let client = daemon.connect().await;
        (backend, client)
    });

    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let data_dirs = format!(
        "{}:/usr/local/share:/usr/share",
        tmp.path().join("share").display()
    );
    let xdp = ChildGuard(
        Command::new(XDP_BIN)
            .arg("--replace")
            .env("DBUS_SESSION_BUS_ADDRESS", &daemon.address)
            .env("XDG_DESKTOP_PORTAL_DIR", &portals_dir)
            .env("XDG_CURRENT_DESKTOP", "pulsetest")
            .env("XDG_DATA_DIRS", data_dirs)
            .env("XDG_RUNTIME_DIR", tmp.path())
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("PATH", path_env)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn xdg-desktop-portal"),
    );

    // Wait until our configured xdg-desktop-portal owns org.freedesktop.portal.Desktop
    // so client calls do not trigger dbus-daemon auto-activation with the host env.
    wait_for_bus_name(&client_bus, PORTAL_DEST, Duration::from_secs(5));

    Some(RealXdpHarness {
        _tmp: tmp,
        _daemon: daemon,
        _xdp: xdp,
        backend_bus,
        client_bus,
        bind_response_code,
        recorded,
    })
}

fn wait_for_bus_name(bus: &Connection, name: &str, timeout: Duration) {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        let owned = zbus::block_on(async {
            bus.call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "NameHasOwner",
                &(name,),
            )
            .await
            .ok()
            .and_then(|reply| reply.body().deserialize::<bool>().ok())
            .unwrap_or(false)
        });
        if owned {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for {name} on test bus");
}

fn emit_real_xdp_signals(backend_bus: &Connection, session_path: &str) {
    zbus::block_on(async {
        let iface = backend_bus
            .object_server()
            .interface::<_, MockImplPortal>(PORTAL_PATH)
            .await
            .expect("impl portal interface");
        let emitter = iface.signal_emitter();
        let sess = ObjectPath::try_from(session_path).unwrap();
        MockImplPortal::activated(emitter, sess.clone(), "play", 100, HashMap::new())
            .await
            .expect("emit impl Activated");
        MockImplPortal::deactivated(emitter, sess.clone(), "play", 101, HashMap::new())
            .await
            .expect("emit impl Deactivated");
        let mut updated = HashMap::new();
        updated.insert("description".to_owned(), Variant::from("Pause / Unpause"));
        updated.insert(
            "trigger_description".to_owned(),
            Variant::from("Ctrl+Alt+Space"),
        );
        MockImplPortal::shortcuts_changed(emitter, sess, vec![("pause".to_owned(), updated)])
            .await
            .expect("emit impl ShortcutsChanged");
    });
}

#[test]
fn real_xdg_desktop_portal_binds_activates_and_configures() {
    let Some(harness) = start_real_xdg_desktop_portal() else {
        return;
    };

    let (tx, rx) = mpsc::channel();
    let service = GlobalShortcutsService::start_on_connection(
        harness.client_bus.clone(),
        PORTAL_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    let ready = rx
        .recv_timeout(WAIT)
        .expect("Ready from real xdg-desktop-portal");
    let GlobalShortcutsEvent::Ready {
        portal_version,
        shortcuts,
    } = ready
    else {
        panic!("expected Ready from real xdg-desktop-portal, got {ready:?}");
    };
    assert_eq!(portal_version, 2);
    assert_eq!(shortcuts.len(), 10);
    assert!(
        shortcuts
            .iter()
            .all(|shortcut| shortcut.trigger_description.is_empty()),
        "default shortcut triggers must be empty: {shortcuts:?}"
    );

    let session_path = {
        let guard = harness.recorded.lock().unwrap();
        assert_eq!(guard.app_id.as_deref(), Some(crate::ID));
        let ids: Vec<&str> = guard
            .bound_shortcuts
            .iter()
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                "previous",
                "play",
                "pause",
                "stop",
                "next",
                "stop-after-current",
                "seek-forward",
                "seek-backward",
                "volume-up",
                "volume-down",
            ]
        );
        for (id, props) in &guard.bound_shortcuts {
            assert!(
                !props.contains_key("preferred_trigger"),
                "shortcut {id} must not set preferred_trigger"
            );
        }
        guard.session_path.clone().expect("impl session path")
    };

    emit_real_xdp_signals(&harness.backend_bus, &session_path);
    assert_eq!(
        rx.recv_timeout(WAIT).expect("Activated via xdp"),
        GlobalShortcutsEvent::Activated(ShortcutAction::Play)
    );
    assert_eq!(
        rx.recv_timeout(WAIT).expect("Deactivated via xdp"),
        GlobalShortcutsEvent::Deactivated(ShortcutAction::Play)
    );
    assert_eq!(
        rx.recv_timeout(WAIT).expect("ShortcutsChanged via xdp"),
        GlobalShortcutsEvent::ShortcutsChanged(vec![BoundShortcut {
            action: ShortcutAction::Pause,
            description: "Pause / Unpause".to_owned(),
            trigger_description: "Ctrl+Alt+Space".to_owned(),
        }])
    );

    service.configure("wayland:xdp-handle".to_owned());
    let deadline = std::time::Instant::now() + WAIT;
    while harness.recorded.lock().unwrap().configure_calls.is_empty()
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(
        harness.recorded.lock().unwrap().configure_calls,
        vec![(session_path, "wayland:xdp-handle".to_owned())]
    );
    drop(service);
}

#[test]
fn real_xdg_desktop_portal_declined_configures_and_recovers_on_retry_bind() {
    let Some(harness) = start_real_xdg_desktop_portal_with_bind_code(1) else {
        return;
    };

    let (tx, rx) = mpsc::channel();
    let service = GlobalShortcutsService::start_on_connection(
        harness.client_bus.clone(),
        PORTAL_DEST.to_owned(),
        move |event| {
            let _ = tx.send(event);
        },
    );

    assert_eq!(
        rx.recv_timeout(WAIT)
            .expect("Declined from real xdg-desktop-portal"),
        GlobalShortcutsEvent::Declined { portal_version: 2 }
    );
    let session_path = harness
        .recorded
        .lock()
        .unwrap()
        .session_path
        .clone()
        .expect("impl session path");

    service.configure("wayland:xdp-declined".to_owned());
    assert!(wait_until(WAIT, || !harness
        .recorded
        .lock()
        .unwrap()
        .configure_calls
        .is_empty()));
    assert_eq!(
        harness.recorded.lock().unwrap().configure_calls,
        vec![(session_path.clone(), "wayland:xdp-declined".to_owned())]
    );

    harness.bind_response_code.store(0, Ordering::Release);
    service.retry_bind();
    assert!(matches!(
        rx.recv_timeout(WAIT)
            .expect("Ready from real xdg-desktop-portal after retry_bind"),
        GlobalShortcutsEvent::Ready {
            portal_version: 2,
            shortcuts
        } if shortcuts.len() == 10
    ));
    let current_session = harness
        .recorded
        .lock()
        .unwrap()
        .session_path
        .clone()
        .expect("impl session path after retry");
    emit_real_xdp_signals(&harness.backend_bus, &current_session);
    assert_eq!(
        rx.recv_timeout(WAIT)
            .expect("Activated via xdp after retry"),
        GlobalShortcutsEvent::Activated(ShortcutAction::Play)
    );
    drop(service);
}

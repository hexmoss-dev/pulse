use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use zbus::{
    Connection,
    connection::Builder,
    message::Header,
    object_server::SignalEmitter,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

use super::*;

const MOCK_DEST: &str = "org.hexmoss.Pulse.TestPortal";
const WAIT: Duration = Duration::from_secs(5);

struct PrivateBus {
    child: Child,
    address: String,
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
        let stdout = child.stdout.take().expect("dbus-daemon stdout");
        let mut reader = BufReader::new(stdout);
        let mut address = String::new();
        reader
            .read_line(&mut address)
            .expect("reads dbus-daemon address");
        Self {
            child,
            address: address.trim().to_owned(),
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

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
struct RecordedCalls {
    bound_shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
    configure_calls: Vec<(String, String)>,
    session_closed: bool,
    session_path: Option<String>,
}

struct MockPortal {
    version: u32,
    bind_response_code: u32,
    hold_create_response: bool,
    custom_request_path: Option<String>,
    configure_fails: bool,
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

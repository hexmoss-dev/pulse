use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, atomic::AtomicU64, mpsc},
    time::{Duration, Instant},
};

use zbus::{Connection, connection::Builder, fdo::DBusProxy, names::BusName};

use super::*;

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

#[test]
fn root_interface_advertises_and_emits_raise() {
    let commands = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&commands);
    let shared = Arc::new(SharedMpris {
        state: Mutex::new(MprisState::default()),
        position_us: AtomicU64::new(0),
        on_command: Box::new(move |cmd| {
            captured
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(cmd);
        }),
        seeked_us: Mutex::new(None),
    });
    let root = RootIface { shared };

    assert!(root.can_raise());
    root.raise();

    let received = commands.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(received.len(), 1);
    assert!(matches!(received[0], MprisCommand::Raise));
}

#[test]
fn player_iface_enforces_can_seek_and_open_uri_bounds() {
    let commands = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&commands);
    let shared = Arc::new(SharedMpris {
        state: Mutex::new(MprisState::default()),
        position_us: AtomicU64::new(0),
        on_command: Box::new(move |cmd| {
            captured
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(cmd);
        }),
        seeked_us: Mutex::new(None),
    });
    let player = PlayerIface {
        shared: Arc::clone(&shared),
    };

    // Stopped with no track: SetPosition(NoTrack) and Seek must emit nothing.
    let no_track = ObjectPath::try_from("/org/mpris/MediaPlayer2/TrackList/NoTrack").unwrap();
    player.set_position(no_track, 1_000_000);
    player.seek(1_000_000);
    assert!(
        commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty(),
        "stopped player must ignore SetPosition and Seek"
    );

    // Playing with a 10s track: past-duration SetPosition is ignored; in-range emits.
    {
        let mut st = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.track_id = 7;
        st.duration = Duration::from_secs(10);
    }
    let track_path = shared.snapshot().object_path();
    player.set_position(track_path.as_ref(), 20_000_000);
    assert!(
        commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty(),
        "SetPosition past duration must be ignored"
    );
    player.set_position(track_path.as_ref(), 5_000_000);
    assert_eq!(
        commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len(),
        1
    );

    // OpenUri rejects non-file schemes, NUL bytes, and oversized URIs.
    let huge = format!("file:///{}", "a".repeat(5000));
    for rejected in [
        "http://example.com/song.mp3",
        "/tmp/bare.mp3",
        "file:///tmp/bad\0.mp3",
        huge.as_str(),
    ] {
        player.open_uri(rejected);
    }
    assert_eq!(
        commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len(),
        1,
        "invalid OpenUri payloads must be ignored"
    );
    player.open_uri("file:///music/valid.flac");
    assert_eq!(
        commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len(),
        2
    );
}

fn send_open_uri_on_loop(
    looping: &mut meridian_loop::Loop,
    client_bus: Connection,
    uri: &'static str,
) {
    let done = Arc::new(AtomicBool::new(false));
    let done_flag = Arc::clone(&done);
    meridian_loop::spawn(async move {
        let dbus = DBusProxy::new(&client_bus).await.expect("dbus proxy");
        let name = BusName::try_from(PRIMARY_BUS_NAME).expect("valid bus name");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dbus.name_has_owner(name.clone()).await.unwrap_or(false) {
            assert!(Instant::now() < deadline, "MPRIS name never appeared");
            meridian_loop::sleep(Duration::from_millis(15)).await;
        }
        client_bus
            .call_method(
                Some(PRIMARY_BUS_NAME),
                MPRIS_PATH,
                Some("org.mpris.MediaPlayer2.Player"),
                "OpenUri",
                &(uri,),
            )
            .await
            .expect("OpenUri D-Bus call succeeds");
        done_flag.store(true, Ordering::Release);
    });
    looping.turn_until(|| done.load(Ordering::Acquire));
}

#[test]
fn headless_dbus_open_uri_delivers_command_over_session_bus() {
    let mut looping = meridian_loop::Loop::new().expect("creates event loop");
    let daemon = PrivateBus::start();
    let (tx, rx) = mpsc::channel();
    let (service_bus, client_bus) = zbus::block_on(async {
        let service_bus = daemon.connect().await;
        let client_bus = daemon.connect().await;
        (service_bus, client_bus)
    });

    let service =
        MprisService::start_on_connection(service_bus, PRIMARY_BUS_NAME.to_owned(), move |cmd| {
            let _ = tx.send(cmd);
        });

    send_open_uri_on_loop(&mut looping, client_bus, "file:///music/test%20song.flac");

    let cmd = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("receives OpenUri command");
    assert!(matches!(
        cmd,
        MprisCommand::OpenUri(ref uri) if uri == "file:///music/test%20song.flac"
    ));
    drop(service);
}

#[test]
fn mpris_service_runs_on_meridian_loop_without_blocking_thread() {
    let mut looping = meridian_loop::Loop::new().expect("creates event loop");
    let daemon = PrivateBus::start();
    let (tx, rx) = mpsc::channel();
    let (service_bus, client_bus) = zbus::block_on(async {
        let service_bus = daemon.connect().await;
        let client_bus = daemon.connect().await;
        (service_bus, client_bus)
    });

    let service =
        MprisService::start_on_connection(service_bus, PRIMARY_BUS_NAME.to_owned(), move |cmd| {
            let _ = tx.send(cmd);
        });

    std::thread::sleep(Duration::from_millis(80));
    let claimed_without_loop = zbus::block_on(async {
        let dbus = DBusProxy::new(&client_bus).await.expect("dbus proxy");
        let name = BusName::try_from(PRIMARY_BUS_NAME).expect("valid bus name");
        dbus.name_has_owner(name).await.unwrap_or(false)
    });
    assert!(
        !claimed_without_loop,
        "MPRIS task claimed bus name off-thread without meridian_loop turning"
    );

    send_open_uri_on_loop(&mut looping, client_bus, "file:///music/loop.flac");

    let cmd = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("receives OpenUri command");
    assert!(matches!(
        cmd,
        MprisCommand::OpenUri(ref uri) if uri == "file:///music/loop.flac"
    ));
    drop(service);
}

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
fn headless_dbus_open_uri_delivers_command_over_session_bus() {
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

    // Wait for the background MPRIS loop to claim the bus name.
    zbus::block_on(async {
        let dbus = DBusProxy::new(&client_bus).await.expect("dbus proxy");
        let name = BusName::try_from(PRIMARY_BUS_NAME).expect("valid bus name");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dbus.name_has_owner(name.clone()).await.unwrap_or(false) {
            assert!(Instant::now() < deadline, "MPRIS name never appeared");
            std::thread::sleep(Duration::from_millis(15));
        }
        client_bus
            .call_method(
                Some(PRIMARY_BUS_NAME),
                MPRIS_PATH,
                Some("org.mpris.MediaPlayer2.Player"),
                "OpenUri",
                &("file:///music/test%20song.flac",),
            )
            .await
            .expect("OpenUri D-Bus call succeeds");
    });

    let cmd = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("receives OpenUri command");
    assert!(matches!(
        cmd,
        MprisCommand::OpenUri(ref uri) if uri == "file:///music/test%20song.flac"
    ));
    drop(service);
}

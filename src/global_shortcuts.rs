//! `org.freedesktop.portal.GlobalShortcuts` (v2) session D-Bus client.
//!
//! Registers discrete playback actions with empty default triggers so users
//! bind keys in system settings or via `ConfigureShortcuts` (when portal
//! version >= 2) without colliding with desktop shortcuts.

mod protocol;

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use zbus::{Connection, MessageStream, OwnedObjectPath, message::Message};

use self::protocol::{
    BindOutcome, Either, OwnerTransition, PORTAL_DEST, RequestContext, SessionCreateOutcome,
    bind_shortcuts, close_session, configure_shortcuts, create_session, handle_portal_signal,
    is_sandboxed, next_message, owner_appeared, owner_transition, probe_portal, push_bounded,
    register_host_app, select_either, subscribe_owner_changes, subscribe_session_streams,
};
use crate::tr;

const CONFIGURE_MIN_VERSION: u32 = 2;

/// Discrete and repeatable global shortcut actions exposed to the desktop portal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShortcutAction {
    Previous,
    Play,
    Pause,
    Stop,
    Next,
    StopAfterCurrent,
    SeekForward,
    SeekBackward,
    VolumeUp,
    VolumeDown,
}

impl ShortcutAction {
    pub const ALL: [Self; 10] = [
        Self::Previous,
        Self::Play,
        Self::Pause,
        Self::Stop,
        Self::Next,
        Self::StopAfterCurrent,
        Self::SeekForward,
        Self::SeekBackward,
        Self::VolumeUp,
        Self::VolumeDown,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Previous => "previous",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Stop => "stop",
            Self::Next => "next",
            Self::StopAfterCurrent => "stop-after-current",
            Self::SeekForward => "seek-forward",
            Self::SeekBackward => "seek-backward",
            Self::VolumeUp => "volume-up",
            Self::VolumeDown => "volume-down",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "previous" => Some(Self::Previous),
            "play" => Some(Self::Play),
            "pause" => Some(Self::Pause),
            "stop" => Some(Self::Stop),
            "next" => Some(Self::Next),
            "stop-after-current" => Some(Self::StopAfterCurrent),
            "seek-forward" => Some(Self::SeekForward),
            "seek-backward" => Some(Self::SeekBackward),
            "volume-up" => Some(Self::VolumeUp),
            "volume-down" => Some(Self::VolumeDown),
            _ => None,
        }
    }

    pub fn description(self) -> String {
        match self {
            Self::Previous => tr!("action-previous"),
            Self::Play => tr!("global-shortcut-play"),
            Self::Pause => tr!("global-shortcut-pause"),
            Self::Stop => tr!("action-stop"),
            Self::Next => tr!("action-next"),
            Self::StopAfterCurrent => tr!("action-stop-after-current"),
            Self::SeekForward => tr!("shortcut-seek-forward"),
            Self::SeekBackward => tr!("shortcut-seek-backward"),
            Self::VolumeUp => tr!("shortcut-volume-up"),
            Self::VolumeDown => tr!("shortcut-volume-down"),
        }
    }

    pub const fn is_repeatable(self) -> bool {
        matches!(
            self,
            Self::SeekForward | Self::SeekBackward | Self::VolumeUp | Self::VolumeDown
        )
    }
}

/// One shortcut entry returned by `BindShortcuts` or `ShortcutsChanged`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundShortcut {
    pub action: ShortcutAction,
    pub description: String,
    pub trigger_description: String,
}

/// Availability and lifecycle state of the `GlobalShortcuts` portal session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GlobalShortcutsStatus {
    #[default]
    Connecting,
    Ready,
    Declined,
    Unavailable,
}

/// UI-facing snapshot of `GlobalShortcuts` portal availability and bindings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalShortcutsState {
    pub status: GlobalShortcutsStatus,
    pub portal_version: u32,
    pub can_configure_shortcuts: bool,
    pub shortcuts: Vec<BoundShortcut>,
}

/// Events delivered from the portal background loop into Pulse's message loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalShortcutsEvent {
    Ready {
        portal_version: u32,
        shortcuts: Vec<BoundShortcut>,
    },
    ShortcutsChanged(Vec<BoundShortcut>),
    Declined {
        portal_version: u32,
    },
    Unavailable,
    Activated(ShortcutAction),
    Deactivated(ShortcutAction),
    ConfigureFailed(String),
}

enum Command {
    Configure { parent_window: String },
    Shutdown,
}

/// Non-blocking handle to the `GlobalShortcuts` background D-Bus client.
pub struct GlobalShortcutsService {
    commands: async_channel::Sender<Command>,
    stop: Arc<AtomicBool>,
}

impl GlobalShortcutsService {
    /// Connects to `org.freedesktop.portal.Desktop` on the session bus in the
    /// background; falls back to `Unavailable` when the portal is absent.
    pub fn start(on_event: impl Fn(GlobalShortcutsEvent) + Send + Sync + 'static) -> Self {
        let (commands, rx) = async_channel::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let bg_stop = Arc::clone(&stop);
        let on_event: Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync> = Arc::new(on_event);
        meridian_loop::bus::spawn(async move {
            let bus = match Connection::session().await {
                Ok(bus) => bus,
                Err(error) => {
                    tracing::debug!("session D-Bus unavailable; GlobalShortcuts disabled: {error}");
                    on_event(GlobalShortcutsEvent::Unavailable);
                    return;
                }
            };
            run_portal_loop(bus, PORTAL_DEST.to_owned(), rx, bg_stop, on_event).await;
        })
        .detach();
        Self { commands, stop }
    }

    /// Inert handle for headless UI tests without a D-Bus portal.
    #[cfg(test)]
    pub fn disabled() -> Self {
        let (commands, _rx) = async_channel::unbounded();
        Self {
            commands,
            stop: Arc::new(AtomicBool::new(true)),
        }
    }

    /// Connects over an explicit bus connection and destination for headless D-Bus tests.
    #[cfg(test)]
    pub fn start_on_connection(
        bus: Connection,
        destination: String,
        on_event: impl Fn(GlobalShortcutsEvent) + Send + Sync + 'static,
    ) -> Self {
        let (commands, rx) = async_channel::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let bg_stop = Arc::clone(&stop);
        let on_event: Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync> = Arc::new(on_event);
        meridian_loop::bus::spawn(run_portal_loop(bus, destination, rx, bg_stop, on_event))
            .detach();
        Self { commands, stop }
    }

    /// Requests the portal's shortcut configuration UI (v2+ portals only).
    pub fn configure(&self, parent_window: String) {
        let _ = self.commands.try_send(Command::Configure { parent_window });
    }
}

impl Drop for GlobalShortcutsService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.commands.try_send(Command::Shutdown);
        self.commands.close();
    }
}

struct PortalSession {
    owner: String,
    version: u32,
    handle: OwnedObjectPath,
    signal_stream: MessageStream,
    session_closed: MessageStream,
}

enum ConnectOutcome {
    Ready(Box<PortalSession>),
    Declined { owner: String },
    RetryNow,
    Failed { failed_owner: Option<String> },
    Shutdown,
}

enum SessionEnd {
    Shutdown,
    OwnerLost,
    OwnerReplaced,
    SessionClosed,
}

enum DeclinedEnd {
    Shutdown,
    OwnerLost,
    OwnerReplaced,
}

struct PortalLoop<'a> {
    bus: &'a Connection,
    dest: &'a str,
    rx: &'a async_channel::Receiver<Command>,
    stop: &'a AtomicBool,
    on_event: &'a Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync>,
}

impl PortalLoop<'_> {
    fn emit_unavailable(&self) {
        if !self.stop.load(Ordering::Acquire) {
            (self.on_event)(GlobalShortcutsEvent::Unavailable);
        }
    }

    fn request_ctx<'a>(&'a self, owner: &'a str) -> RequestContext<'a> {
        RequestContext {
            bus: self.bus,
            dest: self.dest,
            portal_owner: owner,
            rx: self.rx,
        }
    }

    async fn connect(&self, owner_changes: &mut MessageStream) -> ConnectOutcome {
        // Resolve the portal owner via Properties.Get first so Registry.Register
        // targets the exact bus instance that CreateSession will talk to.
        let Some((owner, version)) = probe_portal(self.bus, self.dest).await else {
            self.emit_unavailable();
            return ConnectOutcome::Failed { failed_owner: None };
        };
        if !is_sandboxed() {
            register_host_app(self.bus, &owner).await;
        }
        let handle = match create_session(&self.request_ctx(&owner), owner_changes).await {
            SessionCreateOutcome::Created(handle) => handle,
            SessionCreateOutcome::OwnerReplaced => {
                self.emit_unavailable();
                return ConnectOutcome::RetryNow;
            }
            SessionCreateOutcome::OwnerLost => {
                self.emit_unavailable();
                return ConnectOutcome::Failed { failed_owner: None };
            }
            SessionCreateOutcome::Failed => {
                self.emit_unavailable();
                return ConnectOutcome::Failed {
                    failed_owner: Some(owner),
                };
            }
            SessionCreateOutcome::Shutdown => return ConnectOutcome::Shutdown,
        };
        let (signal_stream, session_closed) =
            match subscribe_session_streams(self.bus, &owner, &handle).await {
                Ok(streams) => streams,
                Err(error) => {
                    tracing::warn!("GlobalShortcuts signal subscription failed: {error}");
                    close_session(self.bus, &owner, &handle).await;
                    self.emit_unavailable();
                    return ConnectOutcome::Failed {
                        failed_owner: Some(owner),
                    };
                }
            };
        let session = PortalSession {
            owner,
            version,
            handle,
            signal_stream,
            session_closed,
        };
        self.finish_bind(session, owner_changes).await
    }

    async fn finish_bind(
        &self,
        mut session: PortalSession,
        owner_changes: &mut MessageStream,
    ) -> ConnectOutcome {
        let outcome = bind_shortcuts(
            &self.request_ctx(&session.owner),
            &session.handle,
            owner_changes,
            &mut session.session_closed,
        )
        .await;
        match outcome {
            BindOutcome::Bound(shortcuts) => {
                (self.on_event)(GlobalShortcutsEvent::Ready {
                    portal_version: session.version,
                    shortcuts,
                });
                ConnectOutcome::Ready(Box::new(session))
            }
            BindOutcome::Declined => {
                close_session(self.bus, &session.owner, &session.handle).await;
                (self.on_event)(GlobalShortcutsEvent::Declined {
                    portal_version: session.version,
                });
                ConnectOutcome::Declined {
                    owner: session.owner,
                }
            }
            BindOutcome::OwnerReplaced => {
                self.emit_unavailable();
                ConnectOutcome::RetryNow
            }
            BindOutcome::OwnerLost => {
                self.emit_unavailable();
                ConnectOutcome::Failed { failed_owner: None }
            }
            BindOutcome::SessionClosed => {
                self.emit_unavailable();
                ConnectOutcome::Failed {
                    failed_owner: Some(session.owner),
                }
            }
            BindOutcome::Failed => {
                close_session(self.bus, &session.owner, &session.handle).await;
                self.emit_unavailable();
                ConnectOutcome::Failed {
                    failed_owner: Some(session.owner),
                }
            }
            BindOutcome::Shutdown => {
                close_session(self.bus, &session.owner, &session.handle).await;
                ConnectOutcome::Shutdown
            }
        }
    }

    async fn drive_active(
        &self,
        mut session: PortalSession,
        owner_changes: &mut MessageStream,
    ) -> SessionEnd {
        while !self.stop.load(Ordering::Acquire) {
            let ended = match next_active_event(&mut session, owner_changes, self.rx).await {
                ActiveEvent::Signal(Some(Ok(msg))) => {
                    handle_portal_signal(&msg, &session.handle, self.on_event);
                    None
                }
                ActiveEvent::SessionClosed(Some(Ok(_))) => {
                    tracing::debug!(
                        "GlobalShortcuts session {} closed by portal",
                        session.handle
                    );
                    self.emit_unavailable();
                    Some(SessionEnd::SessionClosed)
                }
                ActiveEvent::Owner(Some(Ok(msg))) => self.handle_owner_change(&msg, &session.owner),
                ActiveEvent::Signal(Some(Err(error)))
                | ActiveEvent::SessionClosed(Some(Err(error)))
                | ActiveEvent::Owner(Some(Err(error))) => {
                    tracing::debug!("GlobalShortcuts signal stream error: {error}");
                    None
                }
                ActiveEvent::Owner(None) => {
                    self.emit_unavailable();
                    Some(SessionEnd::Shutdown)
                }
                ActiveEvent::Signal(None)
                | ActiveEvent::SessionClosed(None)
                | ActiveEvent::Command(Ok(Command::Shutdown) | Err(_)) => {
                    close_session(self.bus, &session.owner, &session.handle).await;
                    Some(SessionEnd::Shutdown)
                }
                ActiveEvent::Command(Ok(Command::Configure { parent_window })) => {
                    run_configure(self.bus, &mut session, &parent_window, self.on_event).await;
                    None
                }
            };
            if let Some(end) = ended {
                return end;
            }
        }
        close_session(self.bus, &session.owner, &session.handle).await;
        SessionEnd::Shutdown
    }

    fn handle_owner_change(&self, msg: &Message, session_owner: &str) -> Option<SessionEnd> {
        match owner_transition(msg, self.dest, session_owner) {
            OwnerTransition::Unrelated => None,
            OwnerTransition::Lost => {
                tracing::debug!(
                    "GlobalShortcuts portal owner {session_owner} lost for {}",
                    self.dest
                );
                self.emit_unavailable();
                Some(SessionEnd::OwnerLost)
            }
            OwnerTransition::Replaced => {
                tracing::debug!(
                    "GlobalShortcuts portal owner {session_owner} replaced for {}",
                    self.dest
                );
                self.emit_unavailable();
                Some(SessionEnd::OwnerReplaced)
            }
        }
    }

    async fn wait_after_declined(
        &self,
        owner_changes: &mut MessageStream,
        declined_owner: &str,
    ) -> DeclinedEnd {
        while !self.stop.load(Ordering::Acquire) {
            match select_either(next_message(owner_changes), self.rx.recv()).await {
                Either::Left(Some(Ok(msg))) => {
                    match owner_transition(&msg, self.dest, declined_owner) {
                        OwnerTransition::Unrelated => {}
                        OwnerTransition::Lost => {
                            self.emit_unavailable();
                            return DeclinedEnd::OwnerLost;
                        }
                        OwnerTransition::Replaced => {
                            self.emit_unavailable();
                            return DeclinedEnd::OwnerReplaced;
                        }
                    }
                }
                Either::Left(Some(Err(_))) | Either::Right(Ok(Command::Configure { .. })) => {}
                Either::Left(None) | Either::Right(Ok(Command::Shutdown) | Err(_)) => {
                    return DeclinedEnd::Shutdown;
                }
            }
        }
        DeclinedEnd::Shutdown
    }

    async fn wait_for_portal_owner(
        &self,
        owner_changes: &mut MessageStream,
        ignore_owner: Option<&str>,
    ) -> bool {
        while !self.stop.load(Ordering::Acquire) {
            match select_either(next_message(owner_changes), self.rx.recv()).await {
                Either::Left(Some(Ok(msg))) => {
                    if owner_appeared(&msg, self.dest, ignore_owner) {
                        return true;
                    }
                }
                Either::Left(Some(Err(_))) | Either::Right(Ok(Command::Configure { .. })) => {}
                Either::Left(None) | Either::Right(Ok(Command::Shutdown) | Err(_)) => return false,
            }
        }
        false
    }
    async fn run_cycle(&self, owner_changes: &mut MessageStream) -> CycleAction {
        match self.connect(owner_changes).await {
            ConnectOutcome::Ready(session) => {
                self.finish_active_session(*session, owner_changes).await
            }
            ConnectOutcome::Declined { owner } => {
                self.finish_declined_session(&owner, owner_changes).await
            }
            ConnectOutcome::RetryNow => CycleAction::RetryNow,
            ConnectOutcome::Failed { failed_owner } => CycleAction::WaitOwner(failed_owner),
            ConnectOutcome::Shutdown => CycleAction::Shutdown,
        }
    }

    async fn finish_active_session(
        &self,
        session: PortalSession,
        owner_changes: &mut MessageStream,
    ) -> CycleAction {
        match self.drive_active(session, owner_changes).await {
            SessionEnd::Shutdown => CycleAction::Shutdown,
            SessionEnd::OwnerReplaced => CycleAction::RetryNow,
            SessionEnd::OwnerLost | SessionEnd::SessionClosed => CycleAction::WaitOwner(None),
        }
    }

    async fn finish_declined_session(
        &self,
        declined_owner: &str,
        owner_changes: &mut MessageStream,
    ) -> CycleAction {
        match self
            .wait_after_declined(owner_changes, declined_owner)
            .await
        {
            DeclinedEnd::Shutdown => CycleAction::Shutdown,
            DeclinedEnd::OwnerReplaced => CycleAction::RetryNow,
            DeclinedEnd::OwnerLost => CycleAction::WaitOwner(None),
        }
    }
}

enum CycleAction {
    RetryNow,
    WaitOwner(Option<String>),
    Shutdown,
}

async fn run_portal_loop(
    bus: Connection,
    dest: String,
    rx: async_channel::Receiver<Command>,
    stop: Arc<AtomicBool>,
    on_event: Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync>,
) {
    let ctx = PortalLoop {
        bus: &bus,
        dest: &dest,
        rx: &rx,
        stop: &stop,
        on_event: &on_event,
    };
    let mut owner_changes = match subscribe_owner_changes(&bus, &dest).await {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!("GlobalShortcuts NameOwnerChanged subscription failed: {error}");
            ctx.emit_unavailable();
            return;
        }
    };

    while !stop.load(Ordering::Acquire) {
        let wait_failed_owner = match ctx.run_cycle(&mut owner_changes).await {
            CycleAction::RetryNow => continue,
            CycleAction::Shutdown => return,
            CycleAction::WaitOwner(owner) => owner,
        };
        if !ctx
            .wait_for_portal_owner(&mut owner_changes, wait_failed_owner.as_deref())
            .await
        {
            return;
        }
    }
}

enum ActiveEvent {
    Signal(Option<zbus::Result<Message>>),
    SessionClosed(Option<zbus::Result<Message>>),
    Owner(Option<zbus::Result<Message>>),
    Command(Result<Command, async_channel::RecvError>),
}

async fn next_active_event(
    session: &mut PortalSession,
    owner_changes: &mut MessageStream,
    rx: &async_channel::Receiver<Command>,
) -> ActiveEvent {
    let portal_ev = select_either(
        next_message(&mut session.signal_stream),
        next_message(&mut session.session_closed),
    );
    let bus_ev = select_either(portal_ev, next_message(owner_changes));
    match select_either(bus_ev, rx.recv()).await {
        Either::Left(Either::Left(Either::Left(msg))) => ActiveEvent::Signal(msg),
        Either::Left(Either::Left(Either::Right(msg))) => ActiveEvent::SessionClosed(msg),
        Either::Left(Either::Right(msg)) => ActiveEvent::Owner(msg),
        Either::Right(cmd) => ActiveEvent::Command(cmd),
    }
}

async fn run_configure(
    bus: &Connection,
    session: &mut PortalSession,
    parent_window: &str,
    on_event: &Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync>,
) {
    if session.version < CONFIGURE_MIN_VERSION {
        tracing::debug!(
            "ConfigureShortcuts skipped: portal version {} < {CONFIGURE_MIN_VERSION}",
            session.version
        );
        return;
    }
    let mut queued = VecDeque::new();
    let result = meridian_loop::bus::draining(
        configure_shortcuts(bus, &session.owner, &session.handle, parent_window),
        &mut session.signal_stream,
        |item| {
            if let Ok(msg) = item {
                push_bounded(&mut queued, msg);
            }
        },
    )
    .await;
    for msg in queued {
        handle_portal_signal(&msg, &session.handle, on_event);
    }
    if let Err(error) = result {
        on_event(GlobalShortcutsEvent::ConfigureFailed(error.to_string()));
    }
}

#[cfg(test)]
mod tests;

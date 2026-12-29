//! `org.freedesktop.portal.GlobalShortcuts` (v2) session D-Bus client.
//!
//! Registers discrete playback actions with empty default triggers so users
//! bind keys in system settings or via `ConfigureShortcuts` (when portal
//! version >= 2) without colliding with desktop shortcuts.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    task::Poll,
};

use meridian_toolkit::subscription::Stream;
use zbus::{
    Connection, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant, Variant,
    message::{Message, Type as MessageType},
};

use crate::tr;

const PORTAL_DEST: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
const HOST_REGISTRY_IFACE: &str = "org.freedesktop.host.portal.Registry";
const REQUEST_IFACE: &str = "org.freedesktop.portal.Request";
const SESSION_IFACE: &str = "org.freedesktop.portal.Session";
const PROPERTIES_IFACE: &str = "org.freedesktop.DBus.Properties";
const CONFIGURE_MIN_VERSION: u32 = 2;

static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

type PortalShortcutList = Vec<(String, HashMap<String, OwnedVariant>)>;

/// Discrete global shortcut actions exposed to the desktop portal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    Play,
    Pause,
    Stop,
    Previous,
    Next,
    StopAfterCurrent,
}

impl ShortcutAction {
    pub const ALL: [Self; 6] = [
        Self::Play,
        Self::Pause,
        Self::Stop,
        Self::Previous,
        Self::Next,
        Self::StopAfterCurrent,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Stop => "stop",
            Self::Previous => "previous",
            Self::Next => "next",
            Self::StopAfterCurrent => "stop-after-current",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "play" => Some(Self::Play),
            "pause" => Some(Self::Pause),
            "stop" => Some(Self::Stop),
            "previous" => Some(Self::Previous),
            "next" => Some(Self::Next),
            "stop-after-current" => Some(Self::StopAfterCurrent),
            _ => None,
        }
    }

    pub fn description(self) -> String {
        match self {
            Self::Play => tr!("action-play"),
            Self::Pause => tr!("action-pause"),
            Self::Stop => tr!("action-stop"),
            Self::Previous => tr!("action-previous"),
            Self::Next => tr!("action-next"),
            Self::StopAfterCurrent => tr!("action-stop-after-current"),
        }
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
        meridian_loop::spawn_off_thread(move || {
            zbus::block_on(async move {
                let bus = match Connection::session().await {
                    Ok(bus) => bus,
                    Err(error) => {
                        tracing::debug!(
                            "session D-Bus unavailable; GlobalShortcuts disabled: {error}"
                        );
                        on_event(GlobalShortcutsEvent::Unavailable);
                        return;
                    }
                };
                run_portal_loop(bus, PORTAL_DEST.to_owned(), rx, bg_stop, on_event).await;
            });
        });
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
        meridian_loop::spawn_off_thread(move || {
            zbus::block_on(run_portal_loop(bus, destination, rx, bg_stop, on_event));
        });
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
    owner_changes: MessageStream,
    signal_stream: MessageStream,
}

async fn connect_portal_session(
    bus: &Connection,
    dest: &str,
    rx: &async_channel::Receiver<Command>,
    stop: &AtomicBool,
    on_event: &Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync>,
) -> Option<PortalSession> {
    let mut owner_changes = match subscribe_owner_changes(bus, dest).await {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!("GlobalShortcuts NameOwnerChanged subscription failed: {error}");
            on_event(GlobalShortcutsEvent::Unavailable);
            return None;
        }
    };
    if !is_sandboxed() {
        register_host_app(bus, dest).await;
    }
    let Some((owner, version)) = probe_portal(bus, dest).await else {
        on_event(GlobalShortcutsEvent::Unavailable);
        return None;
    };
    let Some(handle) = create_session(bus, dest, &owner, &mut owner_changes, rx).await else {
        if !stop.load(Ordering::Acquire) {
            on_event(GlobalShortcutsEvent::Unavailable);
        }
        return None;
    };
    let signal_stream = match subscribe_portal_signals(bus, &owner).await {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!("GlobalShortcuts signal subscription failed: {error}");
            close_session(bus, dest, &handle).await;
            on_event(GlobalShortcutsEvent::Unavailable);
            return None;
        }
    };
    match bind_shortcuts(bus, dest, &owner, &handle, &mut owner_changes, rx).await {
        Some(BindOutcome::Bound(shortcuts)) => {
            on_event(GlobalShortcutsEvent::Ready {
                portal_version: version,
                shortcuts,
            });
        }
        Some(BindOutcome::Declined) => {
            on_event(GlobalShortcutsEvent::Declined {
                portal_version: version,
            });
        }
        Some(BindOutcome::Failed) | None => {
            close_session(bus, dest, &handle).await;
            if !stop.load(Ordering::Acquire) {
                on_event(GlobalShortcutsEvent::Unavailable);
            }
            return None;
        }
    }
    Some(PortalSession {
        owner,
        version,
        handle,
        owner_changes,
        signal_stream,
    })
}

async fn run_portal_loop(
    bus: Connection,
    dest: String,
    rx: async_channel::Receiver<Command>,
    stop: Arc<AtomicBool>,
    on_event: Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync>,
) {
    let Some(mut session) = connect_portal_session(&bus, &dest, &rx, &stop, &on_event).await else {
        return;
    };

    while !stop.load(Ordering::Acquire) {
        let bus_event = select_either(
            next_message(&mut session.signal_stream),
            next_message(&mut session.owner_changes),
        );
        match select_either(bus_event, rx.recv()).await {
            Either::Left(Either::Left(Some(Ok(msg)))) => {
                handle_portal_signal(&msg, &session.handle, &on_event);
            }
            Either::Left(Either::Right(Some(Ok(msg)))) => {
                if owner_lost_in_message(&msg, &dest, &session.owner) {
                    tracing::debug!(
                        "GlobalShortcuts portal owner {} lost for {dest}",
                        session.owner
                    );
                    if !stop.load(Ordering::Acquire) {
                        on_event(GlobalShortcutsEvent::Unavailable);
                    }
                    return;
                }
            }
            Either::Left(Either::Left(Some(Err(error))) | Either::Right(Some(Err(error)))) => {
                tracing::debug!("GlobalShortcuts signal stream error: {error}");
            }
            Either::Left(Either::Right(None)) => {
                tracing::debug!("GlobalShortcuts NameOwnerChanged stream ended for {dest}");
                if !stop.load(Ordering::Acquire) {
                    on_event(GlobalShortcutsEvent::Unavailable);
                }
                return;
            }
            Either::Left(Either::Left(None)) | Either::Right(Ok(Command::Shutdown) | Err(_)) => {
                break;
            }
            Either::Right(Ok(Command::Configure { parent_window })) => {
                if session.version >= CONFIGURE_MIN_VERSION {
                    if let Err(error) =
                        configure_shortcuts(&bus, &dest, &session.handle, &parent_window).await
                    {
                        on_event(GlobalShortcutsEvent::ConfigureFailed(error.to_string()));
                    }
                } else {
                    tracing::debug!(
                        "ConfigureShortcuts skipped: portal version {} < {CONFIGURE_MIN_VERSION}",
                        session.version
                    );
                }
            }
        }
    }

    close_session(&bus, &dest, &session.handle).await;
}

fn is_sandboxed() -> bool {
    std::path::Path::new("/.flatpak-info").exists() || std::env::var_os("SNAP").is_some()
}

async fn register_host_app(bus: &Connection, dest: &str) {
    let options: HashMap<&str, Variant<'_>> = HashMap::new();
    if let Err(error) = bus
        .call_method(
            Some(dest),
            PORTAL_PATH,
            Some(HOST_REGISTRY_IFACE),
            "Register",
            &(crate::ID, &options),
        )
        .await
    {
        tracing::debug!(
            app_id = crate::ID,
            "host portal Registry.Register skipped for {dest}: {error}"
        );
    }
}

async fn probe_portal(bus: &Connection, dest: &str) -> Option<(String, u32)> {
    // Calling Properties.Get directly lets D-Bus activate an unstarted portal service.
    let reply = bus
        .call_method(
            Some(dest),
            PORTAL_PATH,
            Some(PROPERTIES_IFACE),
            "Get",
            &(PORTAL_IFACE, "version"),
        )
        .await
        .inspect_err(|error| tracing::debug!("GlobalShortcuts probe failed for {dest}: {error}"))
        .ok()?;
    let Some(owner) = reply.header().sender().map(ToString::to_string) else {
        tracing::warn!("GlobalShortcuts probe reply for {dest} lacked a bus sender");
        return None;
    };
    let raw: OwnedVariant = reply
        .body()
        .deserialize()
        .inspect_err(|error| tracing::warn!("GlobalShortcuts version reply malformed: {error}"))
        .ok()?;
    let version = u32::try_from(raw)
        .inspect_err(|error| tracing::warn!("GlobalShortcuts version is not u32: {error}"))
        .ok()?;
    Some((owner, version))
}

async fn create_session(
    bus: &Connection,
    dest: &str,
    portal_owner: &str,
    owner_changes: &mut MessageStream,
    rx: &async_channel::Receiver<Command>,
) -> Option<OwnedObjectPath> {
    let handle_token = next_token("pulse_req");
    let session_token = next_token("pulse_sess");
    let mut responses = subscribe_request_response(bus, portal_owner)
        .await
        .inspect_err(|error| tracing::warn!("CreateSession response subscription failed: {error}"))
        .ok()?;

    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle_token.as_str()));
    options.insert(
        "session_handle_token",
        Variant::from(session_token.as_str()),
    );

    let reply = bus
        .call_method(
            Some(dest),
            PORTAL_PATH,
            Some(PORTAL_IFACE),
            "CreateSession",
            &(&options,),
        )
        .await
        .inspect_err(|error| tracing::warn!("GlobalShortcuts.CreateSession failed: {error}"))
        .ok()?;
    let actual_path: OwnedObjectPath = reply
        .body()
        .deserialize()
        .inspect_err(|error| {
            tracing::warn!("GlobalShortcuts.CreateSession reply malformed: {error}");
        })
        .ok()?;

    let (code, results) = wait_request_response(
        &mut responses,
        owner_changes,
        dest,
        portal_owner,
        actual_path.as_str(),
        rx,
    )
    .await?;
    if code != 0 {
        tracing::warn!("GlobalShortcuts.CreateSession returned response code {code}");
        return None;
    }
    let handle = extract_session_handle(&results);
    if handle.is_none() {
        tracing::warn!("GlobalShortcuts.CreateSession response lacked a valid session_handle");
    }
    handle
}

enum BindOutcome {
    Bound(Vec<BoundShortcut>),
    Declined,
    Failed,
}

async fn bind_shortcuts(
    bus: &Connection,
    dest: &str,
    portal_owner: &str,
    session_handle: &OwnedObjectPath,
    owner_changes: &mut MessageStream,
    rx: &async_channel::Receiver<Command>,
) -> Option<BindOutcome> {
    let handle_token = next_token("pulse_bind");
    let mut responses = subscribe_request_response(bus, portal_owner)
        .await
        .inspect_err(|error| tracing::warn!("BindShortcuts response subscription failed: {error}"))
        .ok()?;

    let descriptions: Vec<(ShortcutAction, String)> = ShortcutAction::ALL
        .into_iter()
        .map(|action| (action, action.description()))
        .collect();
    // Omit preferred_trigger so Pulse never claims default global chords.
    let asked: Vec<(&str, HashMap<&str, Variant<'_>>)> = descriptions
        .iter()
        .map(|(action, desc)| {
            let mut props = HashMap::new();
            props.insert("description", Variant::from(desc.as_str()));
            (action.id(), props)
        })
        .collect();
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle_token.as_str()));

    let reply = bus
        .call_method(
            Some(dest),
            PORTAL_PATH,
            Some(PORTAL_IFACE),
            "BindShortcuts",
            &(session_handle.as_ref(), &asked, "", &options),
        )
        .await
        .inspect_err(|error| tracing::warn!("GlobalShortcuts.BindShortcuts failed: {error}"))
        .ok()?;
    let actual_path: OwnedObjectPath = reply
        .body()
        .deserialize()
        .inspect_err(|error| {
            tracing::warn!("GlobalShortcuts.BindShortcuts reply malformed: {error}");
        })
        .ok()?;

    let (code, results) = wait_request_response(
        &mut responses,
        owner_changes,
        dest,
        portal_owner,
        actual_path.as_str(),
        rx,
    )
    .await?;
    Some(match code {
        0 => BindOutcome::Bound(extract_shortcuts_from_results(&results)),
        1 => BindOutcome::Declined,
        other => {
            tracing::warn!("GlobalShortcuts.BindShortcuts returned response code {other}");
            BindOutcome::Failed
        }
    })
}

async fn configure_shortcuts(
    bus: &Connection,
    dest: &str,
    session_handle: &OwnedObjectPath,
    parent_window: &str,
) -> zbus::Result<()> {
    let options: HashMap<&str, Variant<'_>> = HashMap::new();
    if let Err(error) = bus
        .call_method(
            Some(dest),
            PORTAL_PATH,
            Some(PORTAL_IFACE),
            "ConfigureShortcuts",
            &(session_handle.as_ref(), parent_window, &options),
        )
        .await
    {
        tracing::warn!("GlobalShortcuts.ConfigureShortcuts failed: {error}");
        return Err(error);
    }
    Ok(())
}

async fn close_session(bus: &Connection, dest: &str, session_handle: &OwnedObjectPath) {
    if let Err(error) = bus
        .call_method(
            Some(dest),
            session_handle.as_str(),
            Some(SESSION_IFACE),
            "Close",
            &(),
        )
        .await
    {
        tracing::debug!("GlobalShortcuts session Close failed: {error}");
    }
}

async fn subscribe_owner_changes(bus: &Connection, dest: &str) -> zbus::Result<MessageStream> {
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, dest)
        .build()?;
    MessageStream::for_match_rule(rule, bus, None).await
}

fn owner_lost_in_message(msg: &Message, dest: &str, expected_owner: &str) -> bool {
    let Ok((name, old_owner, new_owner)) = msg.body().deserialize::<(String, String, String)>()
    else {
        return false;
    };
    name == dest && old_owner == expected_owner && new_owner != expected_owner
}

async fn subscribe_request_response(
    bus: &Connection,
    portal_owner: &str,
) -> zbus::Result<MessageStream> {
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(portal_owner)
        .interface(REQUEST_IFACE)
        .member("Response")
        .build()?;
    MessageStream::for_match_rule(rule, bus, None).await
}

async fn subscribe_portal_signals(
    bus: &Connection,
    portal_owner: &str,
) -> zbus::Result<MessageStream> {
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(portal_owner)
        .path(PORTAL_PATH)
        .interface(PORTAL_IFACE)
        .build()?;
    MessageStream::for_match_rule(rule, bus, None).await
}

async fn wait_request_response(
    responses: &mut MessageStream,
    owner_changes: &mut MessageStream,
    dest: &str,
    portal_owner: &str,
    request_path: &str,
    rx: &async_channel::Receiver<Command>,
) -> Option<(u32, HashMap<String, OwnedVariant>)> {
    loop {
        let bus_event = select_either(next_message(responses), next_message(owner_changes));
        match select_either(bus_event, rx.recv()).await {
            Either::Left(Either::Left(Some(Ok(msg)))) => {
                let path_matches = msg
                    .header()
                    .path()
                    .is_some_and(|path| path.as_str() == request_path);
                if path_matches
                    && let Ok(parsed) = msg
                        .body()
                        .deserialize::<(u32, HashMap<String, OwnedVariant>)>()
                {
                    return Some(parsed);
                }
            }
            Either::Left(Either::Right(Some(Ok(msg)))) => {
                if owner_lost_in_message(&msg, dest, portal_owner) {
                    return None;
                }
            }
            Either::Left(Either::Left(Some(Err(_))) | Either::Right(Some(Err(_))))
            | Either::Right(Ok(Command::Configure { .. })) => {}
            Either::Left(Either::Left(None) | Either::Right(None))
            | Either::Right(Ok(Command::Shutdown) | Err(_)) => return None,
        }
    }
}

fn handle_portal_signal(
    msg: &Message,
    session_handle: &OwnedObjectPath,
    on_event: &Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync>,
) {
    let header = msg.header();
    let Some(member) = header.member() else {
        return;
    };
    match member.as_str() {
        "Activated" => {
            if let Ok((path, id, _timestamp, _options)) =
                msg.body()
                    .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedVariant>)>()
                && path == *session_handle
                && let Some(action) = ShortcutAction::from_id(&id)
            {
                on_event(GlobalShortcutsEvent::Activated(action));
            }
        }
        "Deactivated" => {
            if let Ok((path, id, _timestamp, _options)) =
                msg.body()
                    .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedVariant>)>()
                && path == *session_handle
                && let Some(action) = ShortcutAction::from_id(&id)
            {
                on_event(GlobalShortcutsEvent::Deactivated(action));
            }
        }
        "ShortcutsChanged" => {
            if let Ok((path, raw)) = msg
                .body()
                .deserialize::<(OwnedObjectPath, PortalShortcutList)>()
                && path == *session_handle
            {
                on_event(GlobalShortcutsEvent::ShortcutsChanged(
                    parse_bound_shortcuts(raw),
                ));
            }
        }
        _ => {}
    }
}

fn next_token(prefix: &str) -> String {
    let seq = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{}_{}", std::process::id(), seq)
}

fn extract_session_handle(results: &HashMap<String, OwnedVariant>) -> Option<OwnedObjectPath> {
    let raw = results.get("session_handle")?.try_clone().ok()?;
    if let Ok(path) = OwnedObjectPath::try_from(raw.try_clone().ok()?) {
        return Some(path);
    }
    let text = String::try_from(raw).ok()?;
    OwnedObjectPath::try_from(text).ok()
}

fn extract_shortcuts_from_results(results: &HashMap<String, OwnedVariant>) -> Vec<BoundShortcut> {
    let Some(raw) = results.get("shortcuts").and_then(|v| v.try_clone().ok()) else {
        return Vec::new();
    };
    PortalShortcutList::try_from(raw)
        .map(parse_bound_shortcuts)
        .unwrap_or_default()
}

fn parse_bound_shortcuts(raw: PortalShortcutList) -> Vec<BoundShortcut> {
    let mut out = Vec::new();
    for (id, details) in raw {
        let Some(action) = ShortcutAction::from_id(&id) else {
            continue;
        };
        let description = details
            .get("description")
            .and_then(value_as_string)
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| action.description());
        let trigger_description = details
            .get("trigger_description")
            .and_then(value_as_string)
            .unwrap_or_default();
        out.push(BoundShortcut {
            action,
            description,
            trigger_description,
        });
    }
    out
}

fn value_as_string(value: &OwnedVariant) -> Option<String> {
    let cloned = value.try_clone().ok()?;
    String::try_from(cloned).ok()
}

async fn next_message(stream: &mut MessageStream) -> Option<zbus::Result<Message>> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

enum Either<A, B> {
    Left(A),
    Right(B),
}

async fn select_either<A, B>(
    left: impl Future<Output = A>,
    right: impl Future<Output = B>,
) -> Either<A, B> {
    let mut left = std::pin::pin!(left);
    let mut right = std::pin::pin!(right);
    std::future::poll_fn(|cx| {
        if let Poll::Ready(value) = left.as_mut().poll(cx) {
            return Poll::Ready(Either::Left(value));
        }
        if let Poll::Ready(value) = right.as_mut().poll(cx) {
            return Poll::Ready(Either::Right(value));
        }
        Poll::Pending
    })
    .await
}

#[cfg(test)]
mod tests;

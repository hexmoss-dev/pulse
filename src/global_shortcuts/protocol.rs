//! D-Bus wire protocol calls, match-rule subscriptions, and payload parsers
//! for `org.freedesktop.portal.GlobalShortcuts` and `org.freedesktop.host.portal.Registry`.

use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::Poll,
};

use meridian_toolkit::subscription::Stream;
use zbus::{
    Connection, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant, Variant,
    message::{Message, Type as MessageType},
};

use super::{BoundShortcut, Command, GlobalShortcutsEvent, ShortcutAction};

pub(super) const PORTAL_DEST: &str = "org.freedesktop.portal.Desktop";
pub(super) const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
pub(super) const PORTAL_IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
pub(super) const HOST_REGISTRY_IFACE: &str = "org.freedesktop.host.portal.Registry";
pub(super) const REQUEST_IFACE: &str = "org.freedesktop.portal.Request";
pub(super) const SESSION_IFACE: &str = "org.freedesktop.portal.Session";
pub(super) const PROPERTIES_IFACE: &str = "org.freedesktop.DBus.Properties";
/// Matches zbus's default per-stream buffer so draining never stalls the connection reader.
const MAX_EARLY_SIGNALS: usize = 64;

static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

type PortalShortcutList = Vec<(String, HashMap<String, OwnedVariant>)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OwnerTransition {
    Unrelated,
    Lost,
    Replaced,
}

pub(super) enum SessionCreateOutcome {
    Created(OwnedObjectPath),
    OwnerLost,
    OwnerReplaced,
    Failed,
    Shutdown,
}

pub(super) enum BindOutcome {
    Bound(Vec<BoundShortcut>),
    Declined,
    OwnerLost,
    OwnerReplaced,
    SessionClosed,
    Failed,
    Shutdown,
}

pub(super) fn is_sandboxed() -> bool {
    std::path::Path::new("/.flatpak-info").exists() || std::env::var_os("SNAP").is_some()
}

pub(super) async fn register_host_app(bus: &Connection, dest: &str) {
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

pub(super) async fn probe_portal(bus: &Connection, dest: &str) -> Option<(String, u32)> {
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

pub(super) struct RequestContext<'a> {
    pub bus: &'a Connection,
    pub dest: &'a str,
    pub portal_owner: &'a str,
    pub rx: &'a async_channel::Receiver<Command>,
}

pub(super) async fn create_session(
    ctx: &RequestContext<'_>,
    owner_changes: &mut MessageStream,
) -> SessionCreateOutcome {
    let handle_token = next_token("pulse_req");
    let session_token = next_token("pulse_sess");
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle_token.as_str()));
    options.insert(
        "session_handle_token",
        Variant::from(session_token.as_str()),
    );

    match run_portal_request(ctx, "CreateSession", &(&options,), owner_changes, None).await {
        Some(RequestWait::Response(0, results)) => extract_session_handle(&results).map_or_else(
            || {
                tracing::warn!(
                    "GlobalShortcuts.CreateSession response lacked a valid session_handle"
                );
                SessionCreateOutcome::Failed
            },
            SessionCreateOutcome::Created,
        ),
        Some(RequestWait::Response(code, _)) => {
            tracing::warn!("GlobalShortcuts.CreateSession returned response code {code}");
            SessionCreateOutcome::Failed
        }
        Some(RequestWait::OwnerLost) => SessionCreateOutcome::OwnerLost,
        Some(RequestWait::OwnerReplaced) => SessionCreateOutcome::OwnerReplaced,
        Some(RequestWait::SessionClosed) | None => SessionCreateOutcome::Failed,
        Some(RequestWait::Shutdown) => SessionCreateOutcome::Shutdown,
    }
}

pub(super) async fn bind_shortcuts(
    ctx: &RequestContext<'_>,
    session_handle: &OwnedObjectPath,
    owner_changes: &mut MessageStream,
    session_closed: &mut MessageStream,
) -> BindOutcome {
    let handle_token = next_token("pulse_bind");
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

    match run_portal_request(
        ctx,
        "BindShortcuts",
        &(session_handle.as_ref(), &asked, "", &options),
        owner_changes,
        Some(session_closed),
    )
    .await
    {
        Some(RequestWait::Response(0, results)) => {
            BindOutcome::Bound(extract_shortcuts_from_results(&results))
        }
        Some(RequestWait::Response(1, _)) => BindOutcome::Declined,
        Some(RequestWait::Response(other, _)) => {
            tracing::warn!("GlobalShortcuts.BindShortcuts returned response code {other}");
            BindOutcome::Failed
        }
        Some(RequestWait::OwnerLost) => BindOutcome::OwnerLost,
        Some(RequestWait::OwnerReplaced) => BindOutcome::OwnerReplaced,
        Some(RequestWait::SessionClosed) => BindOutcome::SessionClosed,
        Some(RequestWait::Shutdown) => BindOutcome::Shutdown,
        None => BindOutcome::Failed,
    }
}

async fn run_portal_request<B: serde::Serialize + zbus::DynamicType>(
    ctx: &RequestContext<'_>,
    method: &str,
    body: &B,
    owner_changes: &mut MessageStream,
    session_closed: Option<&mut MessageStream>,
) -> Option<RequestWait> {
    let mut responses = subscribe_request_response(ctx.bus, ctx.portal_owner)
        .await
        .inspect_err(|error| tracing::warn!("{method} response subscription failed: {error}"))
        .ok()?;
    let mut early = VecDeque::new();
    let path = call_request_method(
        ctx.bus,
        ctx.portal_owner,
        method,
        body,
        &mut responses,
        &mut early,
    )
    .await?;
    Some(
        wait_request_response(
            ctx,
            &mut early,
            &mut responses,
            owner_changes,
            session_closed,
            path.as_str(),
        )
        .await,
    )
}

async fn call_request_method<B: serde::Serialize + zbus::DynamicType>(
    bus: &Connection,
    portal_owner: &str,
    method: &str,
    body: &B,
    responses: &mut MessageStream,
    early: &mut VecDeque<Message>,
) -> Option<OwnedObjectPath> {
    let reply = meridian_loop::bus::draining(
        bus.call_method(
            Some(portal_owner),
            PORTAL_PATH,
            Some(PORTAL_IFACE),
            method,
            body,
        ),
        responses,
        |item| {
            if let Ok(msg) = item {
                push_bounded(early, msg);
            }
        },
    )
    .await
    .inspect_err(|error| tracing::warn!("GlobalShortcuts.{method} failed: {error}"))
    .ok()?;
    reply
        .body()
        .deserialize::<OwnedObjectPath>()
        .inspect_err(|error| tracing::warn!("GlobalShortcuts.{method} reply malformed: {error}"))
        .ok()
}

pub(super) async fn configure_shortcuts(
    bus: &Connection,
    portal_owner: &str,
    session_handle: &OwnedObjectPath,
    parent_window: &str,
) -> zbus::Result<()> {
    let options: HashMap<&str, Variant<'_>> = HashMap::new();
    if let Err(error) = bus
        .call_method(
            Some(portal_owner),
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

pub(super) async fn close_session(
    bus: &Connection,
    portal_owner: &str,
    session_handle: &OwnedObjectPath,
) {
    if let Err(error) = bus
        .call_method(
            Some(portal_owner),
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

pub(super) async fn subscribe_owner_changes(
    bus: &Connection,
    dest: &str,
) -> zbus::Result<MessageStream> {
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, dest)
        .build()?;
    MessageStream::for_match_rule(rule, bus, None).await
}

pub(super) fn owner_transition(msg: &Message, dest: &str, expected_owner: &str) -> OwnerTransition {
    let Ok((name, old_owner, new_owner)) = msg.body().deserialize::<(String, String, String)>()
    else {
        return OwnerTransition::Unrelated;
    };
    if name != dest || old_owner != expected_owner || new_owner == expected_owner {
        return OwnerTransition::Unrelated;
    }
    if new_owner.is_empty() {
        OwnerTransition::Lost
    } else {
        OwnerTransition::Replaced
    }
}

pub(super) fn owner_appeared(msg: &Message, dest: &str, ignore_owner: Option<&str>) -> bool {
    let Ok((name, _old_owner, new_owner)) = msg.body().deserialize::<(String, String, String)>()
    else {
        return false;
    };
    name == dest && !new_owner.is_empty() && ignore_owner != Some(new_owner.as_str())
}

#[cfg(test)]
pub(super) fn owner_lost_in_message(msg: &Message, dest: &str, expected_owner: &str) -> bool {
    matches!(
        owner_transition(msg, dest, expected_owner),
        OwnerTransition::Lost | OwnerTransition::Replaced
    )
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

pub(super) async fn subscribe_session_streams(
    bus: &Connection,
    owner: &str,
    handle: &OwnedObjectPath,
) -> zbus::Result<(MessageStream, MessageStream)> {
    let portal_rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(owner)
        .path(PORTAL_PATH)
        .interface(PORTAL_IFACE)
        .build()?;
    let closed_rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(owner)
        .path(handle.as_str())
        .interface(SESSION_IFACE)
        .member("Closed")
        .build()?;
    let signal_stream = MessageStream::for_match_rule(portal_rule, bus, None).await?;
    let session_closed = MessageStream::for_match_rule(closed_rule, bus, None).await?;
    Ok((signal_stream, session_closed))
}

enum RequestWait {
    Response(u32, HashMap<String, OwnedVariant>),
    OwnerLost,
    OwnerReplaced,
    SessionClosed,
    Shutdown,
}

fn match_response(
    msg: &Message,
    request_path: &str,
) -> Option<(u32, HashMap<String, OwnedVariant>)> {
    let path_matches = msg
        .header()
        .path()
        .is_some_and(|path| path.as_str() == request_path);
    if !path_matches {
        return None;
    }
    msg.body()
        .deserialize::<(u32, HashMap<String, OwnedVariant>)>()
        .inspect_err(|error| tracing::warn!("GlobalShortcuts Response malformed: {error}"))
        .ok()
}

enum RequestEvent {
    Response(Option<zbus::Result<Message>>),
    SessionClosed(Option<zbus::Result<Message>>),
    Owner(Option<zbus::Result<Message>>),
    Command(Result<Command, async_channel::RecvError>),
}

async fn next_request_event(
    responses: &mut MessageStream,
    session_closed: Option<&mut MessageStream>,
    owner_changes: &mut MessageStream,
    rx: &async_channel::Receiver<Command>,
) -> RequestEvent {
    let closed_ev = async {
        match session_closed {
            Some(stream) => next_message(stream).await,
            None => std::future::pending().await,
        }
    };
    let signal_ev = select_either(next_message(responses), closed_ev);
    let bus_ev = select_either(signal_ev, next_message(owner_changes));
    match select_either(bus_ev, rx.recv()).await {
        Either::Left(Either::Left(Either::Left(msg))) => RequestEvent::Response(msg),
        Either::Left(Either::Left(Either::Right(msg))) => RequestEvent::SessionClosed(msg),
        Either::Left(Either::Right(msg)) => RequestEvent::Owner(msg),
        Either::Right(cmd) => RequestEvent::Command(cmd),
    }
}

async fn wait_request_response(
    ctx: &RequestContext<'_>,
    early: &mut VecDeque<Message>,
    responses: &mut MessageStream,
    owner_changes: &mut MessageStream,
    mut session_closed: Option<&mut MessageStream>,
    request_path: &str,
) -> RequestWait {
    while let Some(msg) = early.pop_front() {
        if let Some((code, results)) = match_response(&msg, request_path) {
            return RequestWait::Response(code, results);
        }
    }
    loop {
        match next_request_event(
            responses,
            session_closed.as_deref_mut(),
            owner_changes,
            ctx.rx,
        )
        .await
        {
            RequestEvent::Response(Some(Ok(msg))) => {
                if let Some((code, results)) = match_response(&msg, request_path) {
                    return RequestWait::Response(code, results);
                }
            }
            RequestEvent::SessionClosed(Some(Ok(_))) => return RequestWait::SessionClosed,
            RequestEvent::Owner(Some(Ok(msg))) => {
                match owner_transition(&msg, ctx.dest, ctx.portal_owner) {
                    OwnerTransition::Unrelated => {}
                    OwnerTransition::Lost => return RequestWait::OwnerLost,
                    OwnerTransition::Replaced => return RequestWait::OwnerReplaced,
                }
            }
            RequestEvent::Response(Some(Err(_)))
            | RequestEvent::SessionClosed(Some(Err(_)))
            | RequestEvent::Owner(Some(Err(_)))
            | RequestEvent::Command(Ok(Command::Configure { .. } | Command::RetryBind)) => {}
            RequestEvent::Response(None)
            | RequestEvent::SessionClosed(None)
            | RequestEvent::Owner(None)
            | RequestEvent::Command(Ok(Command::Shutdown) | Err(_)) => {
                return RequestWait::Shutdown;
            }
        }
    }
}

pub(super) fn handle_portal_signal(
    msg: &Message,
    session_handle: &OwnedObjectPath,
    on_event: &Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync>,
) {
    let header = msg.header();
    let Some(member) = header.member() else {
        return;
    };
    match member.as_str() {
        "Activated" => dispatch_activation(
            msg,
            session_handle,
            "Activated",
            GlobalShortcutsEvent::Activated,
            on_event,
        ),
        "Deactivated" => dispatch_activation(
            msg,
            session_handle,
            "Deactivated",
            GlobalShortcutsEvent::Deactivated,
            on_event,
        ),
        "ShortcutsChanged" => match msg
            .body()
            .deserialize::<(OwnedObjectPath, PortalShortcutList)>()
        {
            Ok((path, raw)) if path == *session_handle => {
                on_event(GlobalShortcutsEvent::ShortcutsChanged(
                    parse_bound_shortcuts(raw),
                ));
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!("malformed GlobalShortcuts.ShortcutsChanged signal: {error}");
            }
        },
        _ => {}
    }
}

fn dispatch_activation(
    msg: &Message,
    session_handle: &OwnedObjectPath,
    member: &str,
    build: fn(ShortcutAction) -> GlobalShortcutsEvent,
    on_event: &Arc<dyn Fn(GlobalShortcutsEvent) + Send + Sync>,
) {
    match msg
        .body()
        .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedVariant>)>()
    {
        Ok((path, id, _timestamp, _options)) if path == *session_handle => {
            if let Some(action) = ShortcutAction::from_id(&id) {
                on_event(build(action));
            } else {
                tracing::debug!("ignoring unknown GlobalShortcuts {member} id {id:?}");
            }
        }
        Ok(_) => {}
        Err(error) => tracing::warn!("malformed GlobalShortcuts.{member} signal: {error}"),
    }
}

pub(super) fn push_bounded(queue: &mut VecDeque<Message>, msg: Message) {
    if queue.len() >= MAX_EARLY_SIGNALS {
        queue.pop_front();
    }
    queue.push_back(msg);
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
        .inspect_err(|error| tracing::warn!("GlobalShortcuts shortcuts result malformed: {error}"))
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
    out.sort_by_key(|shortcut| shortcut.action);
    out
}

pub(super) fn value_as_string(value: &OwnedVariant) -> Option<String> {
    let cloned = value.try_clone().ok()?;
    String::try_from(cloned).ok()
}

pub(super) async fn next_message(stream: &mut MessageStream) -> Option<zbus::Result<Message>> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

pub(super) enum Either<A, B> {
    Left(A),
    Right(B),
}

pub(super) async fn select_either<A, B>(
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

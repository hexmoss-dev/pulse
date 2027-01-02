//! Global playback shortcut actions backed by
//! `meridian_toolkit::global_shortcuts::GlobalShortcuts`.
//!
//! Registers discrete playback actions with empty default triggers so users
//! bind keys in system settings or via `ConfigureShortcuts` without colliding
//! with desktop shortcuts.

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use meridian_toolkit::{
    Exported, Task,
    global_shortcuts::{
        BoundShortcut as ToolkitBoundShortcut, GlobalShortcuts, GlobalShortcutsError,
        ShortcutEvent, ShortcutSpec,
    },
};

use crate::{Message, Pulse, tr};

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
    pub can_configure_shortcuts: bool,
    pub retry_pending: bool,
    pub still_declined: bool,
    pub shortcuts: Vec<BoundShortcut>,
}

/// Events delivered from the portal lifecycle and subscription into Pulse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalShortcutsEvent {
    Ready {
        can_configure: bool,
        shortcuts: Vec<BoundShortcut>,
    },
    ShortcutsChanged(Vec<BoundShortcut>),
    Declined {
        can_configure: bool,
    },
    Unavailable,
    Activated(ShortcutAction),
    Deactivated(ShortcutAction),
    ConfigureUnsupported,
    ConfigureFailed(String),
}

/// Runtime handles for the toolkit `GlobalShortcuts` portal session.
pub struct GlobalShortcutsRuntime {
    pub session: Rc<RefCell<Option<GlobalShortcuts>>>,
    pub bind_task: Option<Task>,
    pub configure_task: Option<Task>,
    pub enabled: bool,
}

impl GlobalShortcutsRuntime {
    pub fn new(enabled: bool) -> Self {
        Self {
            session: Rc::new(RefCell::new(None)),
            bind_task: None,
            configure_task: None,
            enabled,
        }
    }
}

/// Builds the portal shortcut specifications for all Pulse actions.
pub fn shortcut_specs() -> Vec<ShortcutSpec> {
    ShortcutAction::ALL
        .into_iter()
        .map(|action| ShortcutSpec::new(action.id(), action.description()))
        .collect()
}

/// Maps toolkit portal bindings into known, deduplicated Pulse shortcut entries.
pub fn map_bound_shortcuts(entries: Vec<ToolkitBoundShortcut>) -> Vec<BoundShortcut> {
    let mut seen = HashSet::new();
    let mut mapped = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(action) = ShortcutAction::from_id(&entry.id) else {
            continue;
        };
        if !seen.insert(action) {
            continue;
        }
        let description = if entry.description.is_empty() {
            action.description()
        } else {
            entry.description
        };
        mapped.push(BoundShortcut {
            action,
            description,
            trigger_description: entry.trigger_description,
        });
    }
    mapped
}

/// Formats an exported Wayland window handle for XDG portal calls.
pub fn parent_window_handle(exported: Option<&Exported>) -> Option<String> {
    exported
        .map(Exported::handle)
        .filter(|handle| !handle.is_empty())
        .map(|handle| format!("wayland:{handle}"))
}

/// Maps a live toolkit `ShortcutEvent` into a Pulse `GlobalShortcutsEvent`.
pub fn map_portal_event(event: ShortcutEvent) -> Option<GlobalShortcutsEvent> {
    match event {
        ShortcutEvent::Activated { shortcut_id, .. } => {
            ShortcutAction::from_id(&shortcut_id).map(GlobalShortcutsEvent::Activated)
        }
        ShortcutEvent::Deactivated { shortcut_id, .. } => {
            ShortcutAction::from_id(&shortcut_id).map(GlobalShortcutsEvent::Deactivated)
        }
        ShortcutEvent::ShortcutsChanged(entries) => Some(GlobalShortcutsEvent::ShortcutsChanged(
            map_bound_shortcuts(entries),
        )),
        ShortcutEvent::Closed => Some(GlobalShortcutsEvent::Unavailable),
        _ => None,
    }
}

impl Pulse {
    pub(crate) fn start_global_shortcuts(&mut self) {
        let slot = Rc::clone(&self.global_shortcuts.session);
        self.global_shortcuts.bind_task = Some(
            self.sender
                .spawn(async move { open_and_bind_global_shortcuts(slot, None).await }),
        );
    }

    pub(crate) fn configure_global_shortcuts_with_parent(&mut self, exported: Option<Exported>) {
        if !self.can_configure_global_shortcuts() {
            return;
        }
        let Some(session) = self.global_shortcuts.session.borrow().clone() else {
            return;
        };
        let parent = parent_window_handle(exported.as_ref());
        self.global_shortcuts.configure_task = Some(self.sender.spawn(async move {
            let _keep_export = exported;
            match session.configure_shortcuts(parent.as_deref(), None).await {
                Ok(()) => Message::GlobalShortcutsConfigureDone,
                Err(GlobalShortcutsError::Unsupported) => {
                    Message::GlobalShortcuts(GlobalShortcutsEvent::ConfigureUnsupported)
                }
                Err(GlobalShortcutsError::SessionClosed | GlobalShortcutsError::Lost) => {
                    Message::GlobalShortcuts(GlobalShortcutsEvent::Unavailable)
                }
                Err(error) => Message::GlobalShortcuts(GlobalShortcutsEvent::ConfigureFailed(
                    error.to_string(),
                )),
            }
        }));
    }

    pub(crate) fn retry_global_shortcuts_with_parent(&mut self, exported: Option<Exported>) {
        if !self.global_shortcuts_state.retry_pending {
            return;
        }
        let slot = Rc::clone(&self.global_shortcuts.session);
        let existing = self.global_shortcuts.session.borrow().clone();
        let parent = parent_window_handle(exported.as_ref());
        self.global_shortcuts.bind_task = Some(self.sender.spawn(async move {
            let _keep_export = exported;
            if let Some(session) = existing
                && !session.is_closed()
            {
                return bind_existing_global_shortcuts(slot, session, parent).await;
            }
            open_and_bind_global_shortcuts(slot, parent).await
        }));
    }

    pub(crate) fn apply_global_shortcuts_portal_event(&mut self, event: ShortcutEvent) -> bool {
        let Some(mapped) = map_portal_event(event) else {
            return false;
        };
        self.apply_global_shortcuts_event(mapped)
    }

    pub(crate) fn apply_global_shortcuts_event(&mut self, event: GlobalShortcutsEvent) -> bool {
        match event {
            GlobalShortcutsEvent::Ready {
                can_configure,
                shortcuts,
            } => self.apply_global_shortcuts_ready(can_configure, shortcuts),
            GlobalShortcutsEvent::ShortcutsChanged(shortcuts) => {
                self.global_shortcuts_state.shortcuts = shortcuts;
                true
            }
            GlobalShortcutsEvent::Declined { can_configure } => {
                self.apply_global_shortcuts_declined(can_configure)
            }
            GlobalShortcutsEvent::Unavailable => self.apply_global_shortcuts_unavailable(),
            GlobalShortcutsEvent::Activated(action) => self.activate_shortcut_action(action),
            GlobalShortcutsEvent::Deactivated(action) => self.deactivate_shortcut_action(action),
            GlobalShortcutsEvent::ConfigureUnsupported => {
                self.global_shortcuts.configure_task = None;
                let changed = self.global_shortcuts_state.can_configure_shortcuts;
                self.global_shortcuts_state.can_configure_shortcuts = false;
                changed
            }
            GlobalShortcutsEvent::ConfigureFailed(error) => {
                self.global_shortcuts.configure_task = None;
                self.undo_toast = None;
                self.show_toast(tr!("toast-cannot-configure-shortcuts", error = error));
                true
            }
        }
    }

    fn apply_global_shortcuts_ready(
        &mut self,
        can_configure: bool,
        shortcuts: Vec<BoundShortcut>,
    ) -> bool {
        self.global_shortcuts.bind_task = None;
        self.cancel_held_shortcut(true);
        self.global_shortcuts_state = GlobalShortcutsState {
            status: GlobalShortcutsStatus::Ready,
            can_configure_shortcuts: can_configure,
            retry_pending: false,
            still_declined: false,
            shortcuts,
        };
        true
    }

    fn apply_global_shortcuts_declined(&mut self, can_configure: bool) -> bool {
        self.global_shortcuts.bind_task = None;
        self.cancel_held_shortcut(true);
        let retry_pending = std::mem::take(&mut self.global_shortcuts_state.retry_pending);
        let still_declined = retry_pending && self.preferences_open;
        self.global_shortcuts_state = GlobalShortcutsState {
            status: GlobalShortcutsStatus::Declined,
            can_configure_shortcuts: can_configure,
            retry_pending: false,
            still_declined,
            shortcuts: Vec::new(),
        };
        if retry_pending && !self.preferences_open {
            self.undo_toast = None;
            self.show_toast(tr!("toast-global-shortcuts-still-declined"));
        }
        true
    }

    fn apply_global_shortcuts_unavailable(&mut self) -> bool {
        self.global_shortcuts.bind_task = None;
        self.global_shortcuts.configure_task = None;
        self.cancel_held_shortcut(true);
        *self.global_shortcuts.session.borrow_mut() = None;
        self.global_shortcuts_state = GlobalShortcutsState {
            status: GlobalShortcutsStatus::Unavailable,
            can_configure_shortcuts: false,
            retry_pending: false,
            still_declined: false,
            shortcuts: Vec::new(),
        };
        true
    }
}

async fn open_and_bind_global_shortcuts(
    slot: Rc<RefCell<Option<GlobalShortcuts>>>,
    parent: Option<String>,
) -> Message {
    match GlobalShortcuts::open().await {
        Ok(session) => bind_existing_global_shortcuts(slot, session, parent).await,
        Err(error) => {
            tracing::debug!("GlobalShortcuts portal unavailable: {error}");
            *slot.borrow_mut() = None;
            Message::GlobalShortcuts(GlobalShortcutsEvent::Unavailable)
        }
    }
}

async fn bind_existing_global_shortcuts(
    slot: Rc<RefCell<Option<GlobalShortcuts>>>,
    session: GlobalShortcuts,
    parent: Option<String>,
) -> Message {
    let specs = shortcut_specs();
    match session.bind_shortcuts(&specs, parent.as_deref()).await {
        Ok(bound) => {
            *slot.borrow_mut() = Some(session);
            Message::GlobalShortcuts(GlobalShortcutsEvent::Ready {
                can_configure: true,
                shortcuts: map_bound_shortcuts(bound),
            })
        }
        Err(GlobalShortcutsError::Canceled) => {
            *slot.borrow_mut() = Some(session);
            Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
                can_configure: true,
            })
        }
        Err(error) => {
            tracing::debug!("GlobalShortcuts bind failed: {error}");
            *slot.borrow_mut() = None;
            Message::GlobalShortcuts(GlobalShortcutsEvent::Unavailable)
        }
    }
}

#[cfg(test)]
mod tests;

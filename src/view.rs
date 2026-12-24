//! Window bodies: the main window with the deck and the docked playlist, the
//! detached playlist window, the window menu, and the keyboard shortcuts both
//! windows bind.

use std::time::Duration;

use meridian_toolkit::{prelude::*, toolbar_height};

use crate::{MIN_WINDOW_WIDTH, Message, Pulse, SEEK_SECONDS, VOLUME_STEP, config::Config, tr, ui};

pub(crate) const PLAYLIST_WINDOW: &str = "playlist";
const PLAYLIST_WINDOW_SIZE: (u32, u32) = (400, 600);
const UNDO_TOAST_TIMEOUT: Duration = Duration::from_secs(8);

/// A documented shortcut: its name in Keyboard Shortcuts, its keys, and what they tell.
struct Binding {
    label: String,
    keys: &'static [&'static str],
    message: Message,
}

impl Binding {
    fn new(label: String, keys: &'static [&'static str], message: Message) -> Self {
        Self {
            label,
            keys,
            message,
        }
    }
}

impl Pulse {
    fn main_page(&self, cx: &Context) -> Page<Message> {
        let toggle_label = if self.playlist_visible {
            tr!("action-hide-playlist")
        } else {
            tr!("action-show-playlist")
        };
        Page::new(ui::page_content(self, cx))
            .action(add_button())
            .action(
                icon_button("view-list-symbolic", toggle_label)
                    .active(self.playlist_visible)
                    .on_press(Message::TogglePlaylist),
            )
            .when(self.playlist_docked() && self.selecting, |page| {
                page.action_pill(ui::selection_actions(self))
            })
    }

    fn menu(&self) -> Vec<Vec<MenuItem<Message>>> {
        let open = vec![
            MenuItem::new(
                tr!("action-open-files"),
                Message::ChooseFiles { replace: true },
            ),
            MenuItem::new(
                tr!("action-open-folder"),
                Message::ChooseFolder { replace: true },
            ),
            MenuItem::new(
                tr!("action-add-files"),
                Message::ChooseFiles { replace: false },
            ),
            MenuItem::new(
                tr!("action-add-folder"),
                Message::ChooseFolder { replace: false },
            ),
        ];
        let mut playlist = Vec::new();
        if self.can_undo() {
            playlist.push(MenuItem::new(tr!("action-undo"), Message::Undo));
        }
        if !self.queue.is_empty() {
            playlist.push(
                MenuItem::new(tr!("action-clear-playlist"), Message::ClearQueue).destructive(),
            );
        }
        let preferences = vec![MenuItem::new(
            tr!("action-preferences"),
            Message::SetPreferencesOpen(true),
        )];
        vec![open, playlist, preferences]
    }

    fn playlist_window(&self) -> ExtraWindow<Message> {
        let page = Page::new(ui::playlist_window_content(self))
            .title(ui::playlist_title(self))
            .action(add_button())
            .action(ui::select_toggle(self))
            .action(
                icon_button("view-restore-symbolic", tr!("action-attach-playlist"))
                    .on_press(Message::SetPlaylistDetached(false)),
            )
            .when(self.selecting, |page| {
                page.action_pill(ui::selection_actions(self))
            });
        let lifted = ui::lifted_row(self);
        let cleared_toast = self.cleared_toast;
        let selecting = self.selecting;
        ExtraWindow::new(PLAYLIST_WINDOW, tr!("playlist-heading"), move |win_cx| {
            let mut over: Vec<View<Message>> = Vec::new();
            over.extend(lifted);
            if let Some(notice) = cleared_toast_view(cleared_toast, win_cx.suspended()) {
                over.push(notice);
            }
            let body = Body::page(page)
                .shortcuts(shortcut_sections())
                .over(over)
                .on_close(Message::SetPlaylistDetached(false))
                .shortcut("<Control>q", Message::Quit);
            bind_shortcuts(body, selecting)
        })
        .size(PLAYLIST_WINDOW_SIZE.0, PLAYLIST_WINDOW_SIZE.1)
        .window_menu(false)
    }
}

impl App for Pulse {
    type Message = Message;

    fn update(&mut self, message: Message) {
        let _ = self.apply(message);
    }

    fn update_changed(&mut self, message: Message) -> bool {
        self.apply(message)
    }

    fn subscriptions(&self, _cx: &Context) -> Vec<Subscription<Message>> {
        vec![
            self.settings
                .followed::<Config>()
                .map(Message::ConfigChanged),
        ]
    }

    fn body(&self, cx: &Context) -> Body<Message> {
        self.suspended.set(cx.suspended());
        self.toolbar_height
            .set(toolbar_height(cx.style().corner_scale));
        let window_title = self.queue.current().map_or_else(
            || tr!("app-title"),
            |track| tr!("window-title", title = track.title.clone()),
        );
        let docked = self.playlist_docked();
        let compact = self.compact_height();
        let mut over: Vec<View<Message>> = Vec::new();
        if docked {
            over.extend(ui::lifted_row(self));
        }
        if !self.playlist_window_open()
            && let Some(notice) = cleared_toast_view(self.cleared_toast, cx.suspended())
        {
            over.push(notice);
        }
        if self.preferences_open {
            over.push(ui::preferences_dialog(self));
        }
        // The deck always shows whole; without the docked playlist below it,
        // the window is no taller than the deck either.
        let body = Body::page(self.main_page(cx))
            .window_title(window_title)
            .menu(self.menu())
            .shortcuts(shortcut_sections())
            .over(over)
            .on_window_change(Message::WindowChanged)
            .on_close(Message::CloseRequested)
            .window_min_size(MIN_WINDOW_WIDTH, compact.unwrap_or(0))
            .when_some(compact.filter(|_| !docked), |body, height| {
                body.window_max_size(0, height)
            });
        bind_shortcuts(body, self.selecting)
    }

    fn windows(&self) -> Vec<ExtraWindow<Message>> {
        if self.playlist_window_open() {
            vec![self.playlist_window()]
        } else {
            Vec::new()
        }
    }
}

fn add_button() -> Button<Message> {
    icon_button("list-add-symbolic", tr!("action-add-files"))
        .on_press(Message::ChooseFiles { replace: false })
}

fn cleared_toast_view(generation: Option<u64>, suspended: bool) -> Option<View<Message>> {
    let generation = generation?;
    let notice = toast(tr!("toast-playlist-cleared"), Message::DismissClearedToast)
        .action(tr!("action-undo"), Message::Undo);
    let notice = if suspended {
        notice
    } else {
        notice.timeout(UNDO_TOAST_TIMEOUT)
    };
    Some(notice.key(("cleared-toast", generation)).into())
}

fn playback_bindings() -> Vec<Binding> {
    vec![
        Binding::new(
            tr!("shortcut-play-pause"),
            &["space"],
            Message::TogglePlayPause,
        ),
        Binding::new(tr!("action-next"), &["<Control>Right"], Message::Next),
        Binding::new(
            tr!("action-previous"),
            &["<Control>Left"],
            Message::Previous,
        ),
        Binding::new(
            tr!("shortcut-seek-forward"),
            &["Right"],
            Message::SeekBy(SEEK_SECONDS),
        ),
        Binding::new(
            tr!("shortcut-seek-backward"),
            &["Left"],
            Message::SeekBy(-SEEK_SECONDS),
        ),
        Binding::new(
            tr!("shortcut-volume-up"),
            &["equal", "plus", "KP_Add", "<Control>Up"],
            Message::AdjustVolume(VOLUME_STEP),
        ),
        Binding::new(
            tr!("shortcut-volume-down"),
            &["minus", "KP_Subtract", "<Control>Down"],
            Message::AdjustVolume(-VOLUME_STEP),
        ),
        Binding::new(tr!("action-mute"), &["m"], Message::ToggleMute),
        Binding::new(tr!("action-shuffle"), &["s"], Message::ToggleShuffle),
        Binding::new(tr!("shortcut-cycle-repeat"), &["r"], Message::CycleRepeat),
        Binding::new(
            tr!("action-stop-after-current"),
            &["<Control><Shift>s"],
            Message::ToggleStopAfterCurrent,
        ),
    ]
}

fn playlist_bindings() -> Vec<Binding> {
    vec![
        Binding::new(
            tr!("action-open-files"),
            &["<Control>o"],
            Message::ChooseFiles { replace: true },
        ),
        Binding::new(
            tr!("action-open-folder"),
            &["<Control><Shift>o"],
            Message::ChooseFolder { replace: true },
        ),
        Binding::new(
            tr!("shortcut-toggle-playlist"),
            &["F8"],
            Message::TogglePlaylist,
        ),
        Binding::new(
            tr!("shortcut-select-previous"),
            &["Up"],
            Message::SelectAdjacent(-1),
        ),
        Binding::new(
            tr!("shortcut-select-next"),
            &["Down"],
            Message::SelectAdjacent(1),
        ),
        Binding::new(
            tr!("shortcut-play-selected"),
            &["Return", "KP_Enter"],
            Message::PlaySelected,
        ),
        Binding::new(
            tr!("shortcut-move-selected-up"),
            &["<Alt>Up"],
            Message::MoveSelectedTracks(-1),
        ),
        Binding::new(
            tr!("shortcut-move-selected-down"),
            &["<Alt>Down"],
            Message::MoveSelectedTracks(1),
        ),
        Binding::new(
            tr!("shortcut-remove-selected"),
            &["Delete"],
            Message::RemoveSelectedTracks,
        ),
        Binding::new(
            tr!("action-clear-playlist"),
            &["<Control>l"],
            Message::ClearQueue,
        ),
        Binding::new(tr!("action-undo"), &["<Control>z"], Message::Undo),
    ]
}

fn shortcut_sections() -> Vec<ShortcutSection> {
    let section = |title: String, bindings: Vec<Binding>| ShortcutSection {
        title,
        shortcuts: bindings
            .into_iter()
            .map(|binding| {
                let keys = binding.keys.iter().map(|&key| key.to_owned()).collect();
                (binding.label, keys)
            })
            .collect(),
    };
    vec![
        section(tr!("shortcut-section-playback"), playback_bindings()),
        section(tr!("shortcut-section-playlist"), playlist_bindings()),
    ]
}

fn bind_shortcuts(body: Body<Message>, selecting: bool) -> Body<Message> {
    let body = playback_bindings()
        .into_iter()
        .chain(playlist_bindings())
        .flat_map(|binding| {
            binding
                .keys
                .iter()
                .map(move |&key| (key, binding.message.clone()))
        })
        .fold(body, |body, (key, message)| body.shortcut(key, message));
    body.when(selecting, |body| {
        body.shortcut("Escape", Message::SetSelecting(false))
    })
}

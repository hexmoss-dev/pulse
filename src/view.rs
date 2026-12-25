//! Window bodies: the main window with the deck and the docked playlist, the
//! detached playlist window, the window menu, and the keyboard shortcuts both
//! windows bind.

use std::{sync::OnceLock, time::Duration};

use meridian_toolkit::{prelude::*, surface::WindowOptions, toolbar_height};

use crate::{
    MIN_WINDOW_WIDTH, Message, Pulse, SEEK_SECONDS, UndoToastKind, VOLUME_STEP, config::Config, tr,
    ui,
};

pub(crate) const PLAYLIST_WINDOW: &str = "playlist";
const PLAYLIST_WINDOW_SIZE: (u32, u32) = (400, 600);
const PLAYLIST_WINDOW_MIN_HEIGHT: u32 = 280;
const UNDO_TOAST_TIMEOUT: Duration = Duration::from_secs(8);
static SHORTCUT_SECTIONS: OnceLock<Vec<ShortcutSection>> = OnceLock::new();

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
        let select_btn = ui::select_toggle(self, false);
        let title = ui::playlist_title(self);
        let lifted = ui::lifted_row(self);
        let pill_actions = ui::selection_actions(self);
        let undo_toast = self.undo_toast;
        let confirm = self
            .confirm_in_playlist_window
            .then(|| ui::confirm_dialog(self))
            .flatten();
        let selecting = self.selecting;
        let escape_exits_selecting = self.selecting && self.reorder.dragging().is_none();
        let visible = self.playlist_visible;
        let show_drop_halo = self.drop_state == crate::DropState::HoveringPlaylist;
        let queue_len = self.queue.len();
        let track_list = ui::playlist_window_list(self);
        ExtraWindow::new(PLAYLIST_WINDOW, tr!("playlist-heading"), move |win_cx| {
            let page = Page::new(ui::playlist_window_content(
                queue_len,
                track_list,
                show_drop_halo,
                win_cx,
            ))
            .title(title)
            .action(add_button())
            .action(select_btn)
            .action(
                icon_button("view-restore-symbolic", tr!("action-attach-playlist"))
                    .on_press(Message::SetPlaylistDetached(false)),
            )
            .when(selecting, |page| page.action_pill(pill_actions));
            let mut over: Vec<View<Message>> = Vec::new();
            over.extend(lifted);
            if let Some(notice) = undo_toast_view(undo_toast, win_cx.suspended()) {
                over.push(notice);
            }
            if let Some(dialog) = confirm {
                over.push(dialog);
            }
            let body = Body::page(page)
                .shortcuts(shortcut_sections())
                .over(over)
                .window_min_size(MIN_WINDOW_WIDTH, PLAYLIST_WINDOW_MIN_HEIGHT)
                .on_close(Message::SetPlaylistDetached(false))
                .shortcut("<Control>q", Message::Quit);
            bind_shortcuts(body, visible, escape_exits_selecting)
        })
        .options(
            WindowOptions::new()
                .title(tr!("playlist-heading"))
                .tag(PLAYLIST_WINDOW)
                .size(PLAYLIST_WINDOW_SIZE.0, PLAYLIST_WINDOW_SIZE.1),
        )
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
        self.toolbar_height
            .set(toolbar_height(cx.style().corner_scale));
        let window_title = self.queue.current().map_or_else(
            || tr!("app-title"),
            |track| tr!("window-title", title = track.title.clone()),
        );
        let docked = self.playlist_docked();
        let mut over: Vec<View<Message>> = Vec::new();
        if docked {
            over.extend(ui::lifted_row(self));
        }
        if !self.playlist_window_open()
            && let Some(notice) = undo_toast_view(self.undo_toast, cx.suspended())
        {
            over.push(notice);
        }
        if self.preferences_open {
            over.push(ui::preferences_dialog(self));
        }
        if (!self.confirm_in_playlist_window || !self.playlist_window_open())
            && let Some(dialog) = ui::confirm_dialog(self)
        {
            over.push(dialog);
        }
        let (min_width, min_height) = self.main_window_min_size();
        let (max_width, max_height) = self.main_window_max_size();
        // Matching min and max locks the main window's size in both compact and
        // docked floating modes so edge resize and maximizing stay disabled.
        let body = Body::page(self.main_page(cx))
            .window_title(window_title)
            .menu(self.menu())
            .shortcuts(shortcut_sections())
            .over(over)
            .on_window_change(Message::WindowChanged)
            .on_close(Message::CloseRequested)
            .window_min_size(min_width, min_height)
            .window_max_size(max_width, max_height);
        bind_shortcuts(
            body,
            self.playlist_visible,
            self.selecting && self.reorder.dragging().is_none(),
        )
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

fn undo_toast_view(
    toast_state: Option<(u64, UndoToastKind)>,
    suspended: bool,
) -> Option<View<Message>> {
    let (generation, kind) = toast_state?;
    let label_text = match kind {
        UndoToastKind::Cleared => tr!("toast-playlist-cleared"),
        UndoToastKind::Replaced => tr!("toast-playlist-replaced"),
    };
    let notice =
        toast(label_text, Message::DismissUndoToast).action(tr!("action-undo"), Message::Undo);
    let notice = if suspended {
        notice
    } else {
        notice.timeout(UNDO_TOAST_TIMEOUT)
    };
    Some(notice.key(("undo-toast", generation)).into())
}

fn playback_shortcuts() -> [(&'static [&'static str], Message); 11] {
    [
        (&["space"], Message::TogglePlayPause),
        (&["<Control>Right"], Message::Next),
        (&["<Control>Left"], Message::Previous),
        (&["Right"], Message::SeekBy(SEEK_SECONDS)),
        (&["Left"], Message::SeekBy(-SEEK_SECONDS)),
        (
            &["equal", "plus", "KP_Add", "<Control>Up"],
            Message::AdjustVolume(VOLUME_STEP),
        ),
        (
            &["minus", "KP_Subtract", "<Control>Down"],
            Message::AdjustVolume(-VOLUME_STEP),
        ),
        (&["m"], Message::ToggleMute),
        (&["s"], Message::ToggleShuffle),
        (&["r"], Message::CycleRepeat),
        (&["<Control><Shift>s"], Message::ToggleStopAfterCurrent),
    ]
}

fn playlist_shortcuts() -> [(&'static [&'static str], Message); 11] {
    [
        (&["<Control>o"], Message::ChooseFiles { replace: true }),
        (
            &["<Control><Shift>o"],
            Message::ChooseFolder { replace: true },
        ),
        (&["F8"], Message::TogglePlaylist),
        (&["Up"], Message::SelectAdjacent(-1)),
        (&["Down"], Message::SelectAdjacent(1)),
        (&["Return", "KP_Enter"], Message::PlaySelected),
        (&["<Alt>Up"], Message::MoveSelectedTracks(-1)),
        (&["<Alt>Down"], Message::MoveSelectedTracks(1)),
        (&["Delete"], Message::RemoveSelectedTracks),
        (&["<Control>l"], Message::ClearQueue),
        (&["<Control>z"], Message::Undo),
    ]
}

fn build_shortcut_sections() -> Vec<ShortcutSection> {
    let playback_labels = [
        tr!("shortcut-play-pause"),
        tr!("action-next"),
        tr!("action-previous"),
        tr!("shortcut-seek-forward"),
        tr!("shortcut-seek-backward"),
        tr!("shortcut-volume-up"),
        tr!("shortcut-volume-down"),
        tr!("action-mute"),
        tr!("action-shuffle"),
        tr!("shortcut-cycle-repeat"),
        tr!("action-stop-after-current"),
    ];
    let playlist_labels = [
        tr!("action-open-files"),
        tr!("action-open-folder"),
        tr!("shortcut-toggle-playlist"),
        tr!("shortcut-select-previous"),
        tr!("shortcut-select-next"),
        tr!("shortcut-play-selected"),
        tr!("shortcut-move-selected-up"),
        tr!("shortcut-move-selected-down"),
        tr!("shortcut-remove-selected"),
        tr!("action-clear-playlist"),
        tr!("action-undo"),
    ];
    let section = |title: String,
                   labels: [String; 11],
                   specs: [(&'static [&'static str], Message); 11]| {
        ShortcutSection {
            title,
            shortcuts: labels
                .into_iter()
                .zip(specs)
                .map(|(label, (keys, _))| (label, keys.iter().map(|&key| key.to_owned()).collect()))
                .collect(),
        }
    };
    vec![
        section(
            tr!("shortcut-section-playback"),
            playback_labels,
            playback_shortcuts(),
        ),
        section(
            tr!("shortcut-section-playlist"),
            playlist_labels,
            playlist_shortcuts(),
        ),
    ]
}

fn shortcut_sections() -> Vec<ShortcutSection> {
    SHORTCUT_SECTIONS
        .get_or_init(build_shortcut_sections)
        .clone()
}

fn bind_shortcuts(
    mut body: Body<Message>,
    playlist_visible: bool,
    escape_exits_selecting: bool,
) -> Body<Message> {
    for (keys, message) in playback_shortcuts().into_iter().chain(playlist_shortcuts()) {
        let needs_visible_playlist = matches!(
            message,
            Message::SelectAdjacent(_)
                | Message::PlaySelected
                | Message::MoveSelectedTracks(_)
                | Message::RemoveSelectedTracks
        );
        if needs_visible_playlist && !playlist_visible {
            continue;
        }
        for &key in keys {
            body = body.shortcut(key, message.clone());
        }
    }
    body.when(escape_exits_selecting, |body| {
        body.shortcut("Escape", Message::SetSelecting(false))
    })
}

//! Global menu bar definition for Pulse windows, published over
//! `meridian-app-menu-v1` and folded into the in-window menu when no panel
//! host is active.

use meridian_toolkit::{MenuItem, TopMenu};

use crate::{
    Message, Pulse, SEEK_SECONDS, VOLUME_STEP, mpris::PlaybackStatus, queue::RepeatMode, tr,
};

pub(crate) fn app_menu_preferences() -> MenuItem<Message> {
    MenuItem::new(tr!("action-preferences"), Message::SetPreferencesOpen(true))
        .shortcut("<Control>comma")
}

pub(crate) fn quick_menu() -> Vec<Vec<MenuItem<Message>>> {
    vec![vec![
        MenuItem::new(
            tr!("action-open-files"),
            Message::ChooseFiles { replace: true },
        ),
        MenuItem::new(
            tr!("action-open-folder"),
            Message::ChooseFolder { replace: true },
        ),
    ]]
}

pub(crate) fn build(pulse: &Pulse) -> Vec<TopMenu<Message>> {
    vec![
        file_menu(),
        playback_menu(pulse),
        playlist_menu(pulse),
        view_menu(pulse),
    ]
}

fn file_menu() -> TopMenu<Message> {
    TopMenu::new(
        tr!("menu-file"),
        [
            vec![
                MenuItem::new(
                    tr!("action-open-files"),
                    Message::ChooseFiles { replace: true },
                )
                .shortcut("<Control>o"),
                MenuItem::new(
                    tr!("action-open-folder"),
                    Message::ChooseFolder { replace: true },
                )
                .shortcut("<Control><Shift>o"),
            ],
            vec![
                MenuItem::new(
                    tr!("action-add-files"),
                    Message::ChooseFiles { replace: false },
                ),
                MenuItem::new(
                    tr!("action-add-folder"),
                    Message::ChooseFolder { replace: false },
                ),
            ],
        ],
    )
    .mnemonic('f')
}

fn playback_menu(pulse: &Pulse) -> TopMenu<Message> {
    let has_tracks = !pulse.queue.is_empty();
    TopMenu::new(
        tr!("shortcut-section-playback"),
        [
            transport_items(pulse, has_tracks),
            vec![
                MenuItem::new(tr!("shortcut-seek-forward"), Message::SeekBy(SEEK_SECONDS))
                    .shortcut("Right")
                    .enabled(has_tracks),
                MenuItem::new(
                    tr!("shortcut-seek-backward"),
                    Message::SeekBy(-SEEK_SECONDS),
                )
                .shortcut("Left")
                .enabled(has_tracks),
            ],
            vec![
                MenuItem::new(tr!("action-shuffle"), Message::ToggleShuffle)
                    .checked(pulse.queue.shuffle())
                    .shortcut("s"),
                MenuItem::submenu(tr!("menu-repeat"), [repeat_items(pulse.queue.repeat())]),
                MenuItem::new(
                    tr!("action-stop-after-current"),
                    Message::ToggleStopAfterCurrent,
                )
                .checked(pulse.stop_after_current)
                .shortcut("<Control><Shift>s")
                .enabled(has_tracks),
            ],
            volume_items(pulse),
        ],
    )
    .mnemonic('p')
}

fn transport_items(pulse: &Pulse, has_tracks: bool) -> Vec<MenuItem<Message>> {
    let play_label = if pulse.is_playing() {
        tr!("action-pause")
    } else {
        tr!("action-play")
    };
    vec![
        MenuItem::new(play_label, Message::TogglePlayPause)
            .shortcut("space")
            .enabled(has_tracks),
        MenuItem::new(tr!("action-stop"), Message::Stop)
            .enabled(pulse.status != PlaybackStatus::Stopped),
        MenuItem::new(tr!("action-previous"), Message::Previous)
            .shortcut("<Control>Left")
            .enabled(pulse.can_step_previous()),
        MenuItem::new(tr!("action-next"), Message::Next)
            .shortcut("<Control>Right")
            .enabled(pulse.queue.can_go_next()),
    ]
}

fn volume_items(pulse: &Pulse) -> Vec<MenuItem<Message>> {
    vec![
        MenuItem::new(
            tr!("shortcut-volume-up"),
            Message::AdjustVolume(VOLUME_STEP),
        )
        .shortcut("<Control>Up")
        .enabled(pulse.volume < 1.0 - 1e-4),
        MenuItem::new(
            tr!("shortcut-volume-down"),
            Message::AdjustVolume(-VOLUME_STEP),
        )
        .shortcut("<Control>Down")
        .enabled(pulse.volume > 1e-4),
        MenuItem::new(tr!("action-mute"), Message::ToggleMute)
            .checked(pulse.muted)
            .shortcut("m"),
    ]
}

fn repeat_items(repeat: RepeatMode) -> Vec<MenuItem<Message>> {
    [
        (tr!("action-repeat-off"), RepeatMode::Off),
        (tr!("action-repeat-queue"), RepeatMode::Queue),
        (tr!("action-repeat-one"), RepeatMode::One),
    ]
    .into_iter()
    .map(|(label, mode)| MenuItem::new(label, Message::SetRepeat(mode)).radio(repeat == mode))
    .collect()
}

fn playlist_menu(pulse: &Pulse) -> TopMenu<Message> {
    let has_tracks = !pulse.queue.is_empty();
    let playlist_shown = pulse.playlist_docked() || pulse.playlist_window_open();
    let has_selection = playlist_shown && !pulse.selected_ids().is_empty();
    TopMenu::new(
        tr!("playlist-heading"),
        [
            vec![
                MenuItem::new(tr!("action-undo"), Message::Undo)
                    .shortcut("<Control>z")
                    .enabled(pulse.can_undo()),
            ],
            vec![
                MenuItem::new(tr!("action-select-tracks"), Message::ToggleSelecting)
                    .checked(pulse.selecting)
                    .enabled(playlist_shown && has_tracks),
                MenuItem::new(tr!("action-select-all"), Message::SelectAllTracks)
                    .shortcut("<Control>a")
                    .enabled(
                        playlist_shown
                            && has_tracks
                            && pulse.selected_ids().len() < pulse.queue.len(),
                    ),
            ],
            selection_edit_items(pulse, has_selection),
            vec![
                MenuItem::new(tr!("action-clear-playlist"), Message::ClearQueue)
                    .shortcut("<Control>l")
                    .enabled(has_tracks)
                    .destructive(),
            ],
        ],
    )
    .mnemonic('l')
}

fn selection_edit_items(pulse: &Pulse, has_selection: bool) -> Vec<MenuItem<Message>> {
    let (can_move_up, can_move_down) = if has_selection {
        selection_move_bounds(pulse)
    } else {
        (false, false)
    };
    vec![
        MenuItem::new(tr!("action-move-up"), Message::MoveSelectedTracks(-1))
            .shortcut("<Alt>Up")
            .enabled(can_move_up),
        MenuItem::new(tr!("action-move-down"), Message::MoveSelectedTracks(1))
            .shortcut("<Alt>Down")
            .enabled(can_move_down),
        MenuItem::new(tr!("action-remove-selected"), Message::RemoveSelectedTracks)
            .shortcut("Delete")
            .enabled(has_selection)
            .destructive(),
    ]
}

fn selection_move_bounds(pulse: &Pulse) -> (bool, bool) {
    let len = pulse.queue.len();
    let mut count = 0usize;
    let mut first = usize::MAX;
    let mut last = 0usize;
    for &id in pulse.selected_ids() {
        if let Some(index) = pulse.queue.index_of(id) {
            count += 1;
            first = first.min(index);
            last = last.max(index);
        }
    }
    if count == 0 || count >= len {
        return (false, false);
    }
    (last > count - 1, first < len - count)
}

fn view_menu(pulse: &Pulse) -> TopMenu<Message> {
    let playlist_shown = pulse.playlist_docked() || pulse.playlist_window_open();
    let detach_label = if pulse.playlist_detached {
        tr!("action-attach-playlist")
    } else {
        tr!("action-detach-playlist")
    };
    TopMenu::new(
        tr!("menu-view"),
        [
            vec![
                MenuItem::new(tr!("action-show-playlist"), Message::TogglePlaylist)
                    .checked(pulse.playlist_visible)
                    .shortcut("F8"),
                MenuItem::new(detach_label, Message::TogglePlaylistDetached)
                    .shortcut("<Control><Shift>d"),
            ],
            vec![
                MenuItem::new(tr!("action-jump-to-current"), Message::ScrollToCurrentTrack)
                    .enabled(playlist_shown && pulse.queue.current_index().is_some()),
            ],
        ],
    )
    .mnemonic('v')
}

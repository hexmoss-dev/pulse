//! View builders for Pulse: the player deck, the docked and detached
//! playlist, confirmation alerts, and the preferences dialog.

mod deck;
mod playlist;
mod preferences;
mod standalone;

use std::time::Duration;

use meridian_toolkit::{paint, prelude::*, style, toolbar_height};

pub use self::deck::{placeholder_waveform_segments, waveform_segments};
pub use self::playlist::{
    PLAYLIST_DRAG, PlaylistWindowMode, PlaylistWindowView, TrackListCache, TrackListMemo,
    lifted_row, playlist_title, playlist_window_content, select_toggle, selection_actions,
    track_list_memo, track_row_key,
};
#[cfg(test)]
pub use self::playlist::{playing_track_scroll_offset, pressed_with, track_number_width};
pub use self::preferences::preferences_dialog;
pub use self::standalone::{STANDALONE_WIDE_WIDTH, StandalonePlayback};
use crate::{DropState, Message, PendingConfirm, Pulse, tr};

const DROP_INSET: f32 = 8.0;

/// The main window's page: the deck, and the playlist docked under a hairline
/// while it is shown in this window.
pub fn page_content(pulse: &Pulse, cx: &Context) -> View<Message> {
    let top_inset = toolbar_height(cx.style().corner_scale);
    let bottom_clearance = if pulse.playlist_docked() && pulse.selecting {
        Page::action_pill_clearance(cx)
    } else {
        cx.bottom_clearance()
    };
    let mut parts = vec![deck::deck(pulse, cx)];
    if pulse.playlist_docked() {
        let hairline = empty()
            .min_size(0.0, 1.0)
            .background(Paint::Foreground(style::LINE))
            .hidden_from_access();
        #[cfg(test)]
        let hairline = hairline.on_placed(|at| Message::TestPlaced("hairline", at));
        parts.push(hairline);
        parts.push(playlist::docked_panel(pulse, bottom_clearance));
    }
    let body = column(parts).expand().margin(Insets {
        top: top_inset,
        ..Insets::default()
    });
    let mut layers: Vec<View<Message>> = vec![body.into()];
    if pulse.drop_state == DropState::HoveringPlayer {
        layers.push(drop_halo(cx));
    }
    let attaches = pulse.playlist_detached;
    overlay(layers)
        .expand()
        .role(Role::Group)
        .accessible_name(tr!("app-title"))
        .on_drop(move |event| dropped_on_player(event, attaches))
        .into()
}

pub(crate) fn drop_halo(cx: &Context) -> View<Message> {
    let ws = cx.window_state();
    let halo = empty()
        .expand()
        .margin(Insets::all(DROP_INSET))
        .background(paint::ACCENT_SOFT)
        .border(2.0, paint::ACCENT)
        .fade_transition(Spring::QUICK)
        .hidden_from_access()
        .key("drop-halo");
    if ws.fullscreen || ws.maximized {
        halo.radius(10.0)
    } else {
        halo.radius_within(style::WINDOW_RADIUS, DROP_INSET)
    }
}

/// Modal confirmation alert for destructive queue actions.
pub fn confirm_dialog(pulse: &Pulse) -> Option<View<Message>> {
    let pending = pulse.pending_confirm.as_ref()?;
    let (title, body, confirm_label) = match pending {
        PendingConfirm::ClearQueue => (
            tr!("confirm-clear-playlist-title"),
            tr!("confirm-clear-playlist-body", count = pulse.queue.len()),
            tr!("action-clear"),
        ),
        PendingConfirm::RemoveTracks(ids) => {
            let count = ids.len();
            (
                tr!("confirm-remove-tracks-title", count = count),
                tr!("confirm-remove-tracks-body", count = count),
                tr!("action-remove-selected"),
            )
        }
        PendingConfirm::ReplaceQueue(_) => (
            tr!("confirm-replace-playlist-title"),
            tr!("confirm-replace-playlist-body", count = pulse.queue.len()),
            tr!("action-replace"),
        ),
    };
    Some(
        alert(title)
            .body(body)
            .answer(tr!("action-cancel"), Answer::Plain, Message::DismissConfirm)
            .answer(confirm_label, Answer::Destructive, Message::ConfirmPending)
            .escape(Message::DismissConfirm)
            .key("confirm-dialog")
            .into(),
    )
}

/// Formats a duration as `m:ss` (or `h:mm:ss` for tracks 1 hour or longer).
pub fn format_duration(duration: Duration) -> String {
    let total_secs = duration.as_secs();
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

fn carries_playlist(event: &DropEvent) -> bool {
    matches!(&event.carried, DragData::Internal(tag) if tag == PLAYLIST_DRAG)
}

/// What a drag over the main window tells: files open as `open_mode` says,
/// and the detached playlist's header docks the playlist when `attaches`.
pub fn dropped_on_player(event: DropEvent, attaches: bool) -> Option<Message> {
    let playlist = carries_playlist(&event);
    if (playlist && !attaches) || (!playlist && event.carried != DragData::Files) {
        return None;
    }
    Some(match event.phase {
        DropPhase::Over => Message::DropHover(DropState::HoveringPlayer),
        DropPhase::Dropped(DropData::Files(uris)) => dropped_files(&uris, false),
        DropPhase::Dropped(DropData::Internal(_)) => Message::AttachDropped,
        DropPhase::Left | DropPhase::Dropped(_) => Message::DropHover(DropState::Idle),
    })
}

/// What a drag over the detached playlist window tells: files open as
/// `open_mode` says; its own header is not taken back by itself.
pub fn dropped_on_playlist(event: DropEvent) -> Option<Message> {
    if event.carried != DragData::Files {
        return None;
    }
    Some(match event.phase {
        DropPhase::Over => Message::DropHover(DropState::HoveringPlaylist),
        DropPhase::Dropped(DropData::Files(uris)) => dropped_files(&uris, true),
        DropPhase::Left | DropPhase::Dropped(_) => Message::DropHover(DropState::Idle),
    })
}

fn dropped_files(uris: &[String], from_playlist: bool) -> Message {
    Message::DropFiles {
        paths: uris
            .iter()
            .filter_map(|uri| crate::library::path_of(uri))
            .collect(),
        from_playlist,
    }
}

//! View builders for Pulse: the player deck, the docked and detached
//! playlist, and the preferences dialog.

mod deck;
mod playlist;
mod preferences;

use std::time::Duration;

use meridian_toolkit::{paint, prelude::*, style};

pub use self::deck::{placeholder_waveform_segments, waveform_segments};
#[cfg(test)]
pub use self::playlist::pressed_with;
pub use self::playlist::{
    PLAYLIST_DRAG, TrackListCache, lifted_row, playlist_title, playlist_window_content,
    select_toggle, selection_actions, track_row_key,
};
pub use self::preferences::preferences_dialog;
use crate::{DropState, Message, Pulse, tr};

const DROP_INSET: f32 = 8.0;

/// The main window's page: the deck, and the playlist docked under a hairline
/// while it is shown in this window.
pub fn page_content(pulse: &Pulse, cx: &Context) -> View<Message> {
    let mut parts = vec![deck::deck(pulse, cx)];
    if pulse.playlist_docked() {
        let hairline = empty()
            .min_size(0.0, 1.0)
            .background(Paint::Foreground(style::LINE))
            .hidden_from_access();
        #[cfg(test)]
        let hairline = hairline.on_placed(|at| Message::TestPlaced("hairline", at));
        parts.push(hairline);
        parts.push(playlist::docked_panel(pulse));
    }
    let mut layers: Vec<View<Message>> = vec![column(parts).expand().into()];
    if pulse.drop_state == DropState::Hovering {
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

fn drop_halo(cx: &Context) -> View<Message> {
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
        DropPhase::Over => Message::DropHover(true),
        DropPhase::Dropped(DropData::Files(uris)) => dropped_files(&uris),
        DropPhase::Dropped(DropData::Internal(_)) => Message::AttachDropped,
        DropPhase::Left | DropPhase::Dropped(_) => Message::DropHover(false),
    })
}

/// What a drag over the detached playlist window tells: files open as
/// `open_mode` says; its own header is not taken back by itself.
pub fn dropped_on_playlist(event: DropEvent) -> Option<Message> {
    if event.carried != DragData::Files {
        return None;
    }
    Some(match event.phase {
        DropPhase::Dropped(DropData::Files(uris)) => dropped_files(&uris),
        DropPhase::Over | DropPhase::Left | DropPhase::Dropped(_) => Message::DropHover(false),
    })
}

fn dropped_files(uris: &[String]) -> Message {
    Message::DropFiles(
        uris.iter()
            .filter_map(|uri| crate::library::path_of(uri))
            .collect(),
    )
}

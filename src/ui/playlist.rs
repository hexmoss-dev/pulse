//! The playlist: its panel docked under the deck, the detached window's
//! content, the rows both share, and the actions on chosen rows.

use meridian_toolkit::{paint, prelude::*, style};

use super::{dropped_on_playlist, format_duration};
use crate::{Message, Pulse, queue::QueueItem, tr};

/// What the playlist's header carries in a drag, taken by Pulse's own windows alone.
pub const PLAYLIST_DRAG: &str = "org.hexmoss.Pulse.playlist";
/// Tint of a chosen row, the selection accent share.
const SELECTED_TINT: f32 = 0.3;
const LIST_SIDES: f32 = 12.0;
/// Room under the last row while choosing rows: the action pill is 60 px
/// tall and floats 30 px over the window's bottom.
const PILL_CLEARANCE: f32 = 102.0;

/// The key of a track's row, for revealing it in the list.
pub fn track_row_key(id: u64) -> (&'static str, u64) {
    ("track", id)
}

/// "Playlist", or how many rows are chosen while choosing rows.
pub fn playlist_title(pulse: &Pulse) -> String {
    if pulse.selecting {
        tr!(
            "playlist-selected-count",
            count = pulse.selected_ids().len()
        )
    } else {
        tr!("playlist-heading")
    }
}

/// The playlist under the deck: its header, dragged off the window to detach
/// it, over its rows.
pub fn docked_panel(pulse: &Pulse) -> View<Message> {
    let heading = col![
        label(playlist_title(pulse))
            .font(Font::HEADING)
            .ellipsize()
            .align(Align::Start, Align::Center),
        label(tr!("queue-track-count", count = pulse.queue.len()))
            .font(Font::SMALL)
            .opacity(style::DIM)
            .align(Align::Start, Align::Center),
    ]
    .spacing(2.0)
    .expand_width();
    let header = row![
        heading,
        select_toggle(pulse),
        clear_button(pulse),
        icon_button("window-new-symbolic", tr!("action-detach-playlist"))
            .flat()
            .on_press(Message::SetPlaylistDetached(true)),
    ]
    .spacing(4.0)
    .align(Align::Fill, Align::Center)
    .padding(Insets::xy(LIST_SIDES + 4.0, 8.0))
    .draggable_internal(PLAYLIST_DRAG, drag_preview)
    .detaches(Message::DetachCarried);
    col![header, track_list(pulse)].expand().into()
}

/// The detached window's page: a header dragged onto the main window to dock
/// the playlist again, over its rows.
pub fn playlist_window_content(pulse: &Pulse) -> View<Message> {
    let header = row![
        label(tr!("queue-track-count", count = pulse.queue.len()))
            .font(Font::SMALL)
            .opacity(style::DIM)
            .expand_width()
            .align(Align::Start, Align::Center),
        clear_button(pulse),
    ]
    .spacing(4.0)
    .align(Align::Fill, Align::Center)
    .padding(Insets::xy(LIST_SIDES + 4.0, 4.0))
    .draggable_internal(PLAYLIST_DRAG, drag_preview);
    overlay![col![header, track_list(pulse)].expand()]
        .expand()
        .role(Role::Group)
        .accessible_name(tr!("playlist-heading"))
        .on_drop(dropped_on_playlist)
        .into()
}

fn drag_preview(_: &DragPreview) -> View<Message> {
    pill(
        label(tr!("playlist-heading"))
            .font(Font::HEADING)
            .align(Align::Center, Align::Center)
            .margin(Insets::x(12.0)),
        Insets::all(0.0),
    )
}

pub fn select_toggle(pulse: &Pulse) -> Button<Message> {
    icon_button("selection-mode-symbolic", tr!("action-select-tracks"))
        .flat()
        .active(pulse.selecting)
        .enabled(!pulse.queue.is_empty())
        .on_press(Message::ToggleSelecting)
}

fn clear_button(pulse: &Pulse) -> Button<Message> {
    icon_button("edit-clear-all-symbolic", tr!("action-clear-playlist"))
        .flat()
        .enabled(!pulse.queue.is_empty())
        .on_press(Message::ClearQueue)
}

fn track_list(pulse: &Pulse) -> View<Message> {
    if pulse.queue.is_empty() {
        return label(tr!("queue-empty-description"))
            .opacity(style::DIM)
            .wrap()
            .centered()
            .align(Align::Center, Align::Center)
            .margin(Insets::all(LIST_SIDES))
            .expand()
            .into();
    }
    let total = pulse.queue.len();
    let current = pulse.queue.current().map(|item| item.id);
    let rows: Vec<(u64, View<Message>)> = pulse
        .queue
        .items()
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let active = current == Some(item.id);
            (item.id, track_row(pulse, item, index, total, active))
        })
        .collect();
    let card = pulse
        .reorder
        .card(0, rows, Message::QueueReorder)
        .align(Align::Fill, Align::Start);
    #[cfg(test)]
    let card = card.on_placed(|at| Message::TestPlaced("playlist", at));
    let bottom = if pulse.selecting {
        PILL_CLEARANCE
    } else {
        LIST_SIDES
    };
    scroll(
        Axis::Down,
        card.margin(Insets {
            top: 0.0,
            right: LIST_SIDES,
            bottom,
            left: LIST_SIDES,
        }),
    )
    .expand()
    .into()
}

/// What a pointer press on a row tells: Ctrl adds or removes it from the
/// selection, Shift selects the rows up to it, and a plain press selects it alone.
pub fn pressed_with(id: u64, keys: Modifiers) -> Message {
    if keys.control {
        Message::ToggleTrackSelected(id)
    } else if keys.shift {
        Message::SelectTrackRange(id)
    } else {
        Message::SetSelection(vec![id])
    }
}

fn track_row(
    pulse: &Pulse,
    item: &QueueItem,
    index: usize,
    total: usize,
    active: bool,
) -> View<Message> {
    let id = item.id;
    let selected = pulse.is_selected(id);
    let title = label(item.title.clone())
        .ellipsize()
        .align(Align::Start, Align::Center);
    let title = if active {
        title.font(Font::HEADING).color(paint::ACCENT_TEXT)
    } else {
        title
    };
    let artist = item.artist.clone().unwrap_or_else(|| tr!("unknown-artist"));
    let duration = item.duration.map(|duration| {
        label(format_duration(duration))
            .font(Font::SMALL.tabular())
            .opacity(style::DIM)
    });
    let area = row![
        col![
            title,
            label(artist)
                .font(Font::SMALL)
                .opacity(style::DIM)
                .ellipsize()
                .align(Align::Start, Align::Center),
        ]
        .spacing(2.0)
        .expand_width(),
        ..duration,
    ]
    .spacing(8.0)
    .expand_width()
    .align(Align::Fill, Align::Center)
    .accessible_name(item.title.clone())
    .selected(selected)
    .focusable(false)
    .cursor(Cursor::Pointer);
    // Choosing rows, a press of any kind chooses; otherwise a click selects,
    // a double click plays, and a tap plays at once.
    let area = if pulse.selecting {
        area.on_press(Message::ToggleTrackSelected(id))
    } else {
        area.on_press_with(move |keys| pressed_with(id, keys))
            .on_double_click(Message::SelectTrack(id))
            .on_touch_press(Message::SelectTrack(id))
    };
    let check = pulse.selecting.then(|| {
        check(selected)
            .align(Align::Center, Align::Center)
            .on_press(Message::ToggleTrackSelected(id))
    });
    let row_view = row![..check, drag_handle(), area, row_actions(id, index, total),]
        .spacing(8.0)
        .align(Align::Fill, Align::Center)
        .padding(Insets::xy(LIST_SIDES, 4.0))
        .min_size(0.0, row_height())
        .key(track_row_key(id));
    if selected {
        row_view
            .background(paint::ACCENT.opacity(SELECTED_TINT))
            .into()
    } else if active {
        row_view.background(paint::ACCENT_SOFT).into()
    } else {
        row_view.into()
    }
}

fn row_actions(id: u64, index: usize, total: usize) -> View<Message> {
    icon_button("view-more-symbolic", tr!("action-track-actions"))
        .flat()
        .popover_on_press_lazy(
            Side::Bottom,
            move || {
                let reorder = vec![
                    MenuItem::new(tr!("action-move-up"), Message::MoveTrack(id, -1))
                        .enabled(index > 0),
                    MenuItem::new(tr!("action-move-down"), Message::MoveTrack(id, 1))
                        .enabled(index + 1 < total),
                ];
                let remove = vec![
                    MenuItem::new(tr!("action-remove-track"), Message::RemoveTrack(id))
                        .destructive(),
                ];
                menu([reorder, remove])
            },
            None,
        )
        .into()
}

/// The rows lifted off the list while they are dragged into place.
pub fn lifted_row(pulse: &Pulse) -> Option<View<Message>> {
    pulse.reorder.lifted(|id| {
        let total = pulse.queue.len();
        let current = pulse.queue.current().map(|item| item.id);
        pulse
            .queue
            .items()
            .iter()
            .enumerate()
            .find(|(_, item)| item.id == *id)
            .map_or_else(empty, |(index, item)| {
                track_row(pulse, item, index, total, current == Some(*id))
            })
    })
}

/// What can be done with the chosen rows, on the pill at the window's bottom.
pub fn selection_actions(pulse: &Pulse) -> Vec<PillAction<Message>> {
    let chosen = !pulse.selected_ids().is_empty();
    vec![
        PillAction::new(
            "go-up-symbolic",
            tr!("action-move-up"),
            chosen.then_some(Message::MoveSelectedTracks(-1)),
        ),
        PillAction::new(
            "go-down-symbolic",
            tr!("action-move-down"),
            chosen.then_some(Message::MoveSelectedTracks(1)),
        ),
        PillAction::new(
            "user-trash-symbolic",
            tr!("action-remove-selected"),
            chosen.then_some(Message::RemoveSelectedTracks),
        )
        .destructive(),
        PillAction::new(
            "object-select-symbolic",
            tr!("action-done"),
            Some(Message::SetSelecting(false)),
        ),
    ]
}

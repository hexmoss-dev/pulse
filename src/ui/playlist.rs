//! The playlist: its panel docked under the deck, the detached window's
//! content, the rows both share, and the actions on chosen rows.

#[cfg(test)]
use std::cell::Cell;
use std::{collections::HashSet, rc::Rc};

use meridian_toolkit::{paint, prelude::*, style};

use super::{drop_halo, dropped_on_playlist, format_duration};
use crate::{Message, Pulse, queue::QueueItem, tr};

/// What the playlist's header carries in a drag, taken by Pulse's own windows alone.
pub const PLAYLIST_DRAG: &str = "org.hexmoss.Pulse.playlist";
/// Tint of a chosen row, the selection accent share.
const SELECTED_TINT: f32 = 0.3;
const LIST_SIDES: f32 = 12.0;
/// Room under the last row while choosing rows: the action pill is 60 px
/// tall and floats 30 px over the window's bottom.
const PILL_CLEARANCE: f32 = 102.0;
/// Trailing space on lifted multi-row previews so durations clear the count badge.
const BADGE_CLEARANCE: f32 = 32.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowTrailing {
    Actions,
    None,
    BadgeClearance,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TrackListKey {
    queue_rev: u64,
    current_id: Option<u64>,
    selection_rev: u64,
    selecting: bool,
    drag_slot: Option<(u64, Option<usize>, usize)>,
    row_height_bits: u32,
}

#[derive(Clone)]
struct TrackListMemo {
    key: TrackListKey,
    items: Rc<Vec<Rc<QueueItem>>>,
    selected: Rc<HashSet<u64>>,
    reorder: Rc<Reorder<u64>>,
    #[cfg(test)]
    rows_built: Rc<Cell<usize>>,
}

impl PartialEq for TrackListMemo {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

/// Cached memo key and shared snapshots for the playlist rows so playback
/// ticks, waveform scrubbing, and same-slot drag moves skip rebuilding rows.
pub struct TrackListCache {
    memo: TrackListMemo,
}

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
        select_toggle(pulse, true),
        clear_button(!pulse.queue.is_empty()),
        icon_button("window-new-symbolic", tr!("action-detach-playlist"))
            .flat()
            .on_press(Message::SetPlaylistDetached(true)),
    ]
    .spacing(4.0)
    .align(Align::Fill, Align::Center)
    .padding(Insets::xy(LIST_SIDES + 4.0, 8.0))
    .cursor(Cursor::Grab)
    .draggable_internal(PLAYLIST_DRAG, drag_preview)
    .detaches(Message::DetachCarried);
    col![header, track_list(pulse)].expand().into()
}

pub fn playlist_window_list(pulse: &Pulse) -> View<Message> {
    track_list(pulse)
}

/// The detached window's page: a header dragged onto the main window to dock
/// the playlist again, over its rows.
pub fn playlist_window_content(
    queue_len: usize,
    list: View<Message>,
    show_drop_halo: bool,
    cx: &Context,
) -> View<Message> {
    let header = row![
        label(tr!("queue-track-count", count = queue_len))
            .font(Font::SMALL)
            .opacity(style::DIM)
            .expand_width()
            .align(Align::Start, Align::Center),
        clear_button(queue_len > 0),
    ]
    .spacing(4.0)
    .align(Align::Fill, Align::Center)
    .padding(Insets::xy(LIST_SIDES + 4.0, 4.0))
    .cursor(Cursor::Grab)
    .draggable_internal(PLAYLIST_DRAG, drag_preview);
    let mut layers: Vec<View<Message>> = vec![col![header, list].expand().into()];
    if show_drop_halo {
        layers.push(drop_halo(cx));
    }
    overlay(layers)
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

pub fn select_toggle(pulse: &Pulse, flat: bool) -> Button<Message> {
    let button = icon_button("selection-mode-symbolic", tr!("action-select-tracks"))
        .active(pulse.selecting)
        .enabled(!pulse.queue.is_empty())
        .on_press(Message::ToggleSelecting);
    if flat { button.flat() } else { button }
}

fn clear_button(enabled: bool) -> Button<Message> {
    icon_button("edit-clear-all-symbolic", tr!("action-clear-playlist"))
        .flat()
        .enabled(enabled)
        .on_press(Message::ClearQueue)
}

fn drag_slot_key(reorder: &Reorder<u64>) -> Option<(u64, Option<usize>, usize)> {
    reorder.dragging().map(|&id| {
        let slot = match reorder.target() {
            Some(ReorderTarget::Slot { group: 0, index }) => Some(*index),
            _ => None,
        };
        (id, slot, reorder.dragging_items().len())
    })
}

fn track_list_memo(pulse: &Pulse) -> TrackListMemo {
    let key = TrackListKey {
        queue_rev: pulse.queue.revision(),
        current_id: pulse.queue.current().map(|item| item.id),
        selection_rev: pulse.selection_rev,
        selecting: pulse.selecting,
        drag_slot: drag_slot_key(&pulse.reorder),
        row_height_bits: row_height().to_bits(),
    };
    let mut slot = pulse.track_list_cache.borrow_mut();
    if let Some(cached) = slot.as_ref()
        && cached.memo.key == key
    {
        return cached.memo.clone();
    }
    let items = match slot.as_ref() {
        Some(cached) if cached.memo.key.queue_rev == key.queue_rev => Rc::clone(&cached.memo.items),
        _ => Rc::new(pulse.queue.items().to_vec()),
    };
    let selected = match slot.as_ref() {
        Some(cached) if cached.memo.key.selection_rev == key.selection_rev => {
            Rc::clone(&cached.memo.selected)
        }
        _ => Rc::new(pulse.selected_set.clone()),
    };
    let reorder = match slot.as_ref() {
        Some(cached) if cached.memo.key.drag_slot == key.drag_slot => {
            Rc::clone(&cached.memo.reorder)
        }
        _ => Rc::new(pulse.reorder.clone()),
    };
    let built = TrackListMemo {
        key,
        items,
        selected,
        reorder,
        #[cfg(test)]
        rows_built: Rc::clone(&pulse.test_rows_built),
    };
    *slot = Some(TrackListCache {
        memo: built.clone(),
    });
    built
}

fn track_list(pulse: &Pulse) -> View<Message> {
    memo(track_list_memo(pulse), build_track_list).expand()
}

fn build_track_list(data: &TrackListMemo) -> View<Message> {
    if data.items.is_empty() {
        return label(tr!("queue-empty-description"))
            .opacity(style::DIM)
            .wrap()
            .centered()
            .align(Align::Center, Align::Center)
            .margin(Insets::all(LIST_SIDES))
            .expand()
            .into();
    }
    let items = Rc::clone(&data.items);
    let selected = Rc::clone(&data.selected);
    let total = items.len();
    let current = data.key.current_id;
    let selecting = data.key.selecting;
    let estimated_row_height = f32::from_bits(data.key.row_height_bits);
    let unknown_artist = tr!("unknown-artist");
    let track_actions = tr!("action-track-actions");
    #[cfg(test)]
    let rows_built = Rc::clone(&data.rows_built);
    let card = data
        .reorder
        .lazy_card(
            0,
            total,
            estimated_row_height,
            |index| data.items[index].id,
            move |index, _| {
                #[cfg(test)]
                rows_built.set(rows_built.get() + 1);
                let item = &items[index];
                let active = current == Some(item.id);
                let is_selected = selected.contains(&item.id);
                track_row(
                    item,
                    index,
                    total,
                    active,
                    is_selected,
                    selecting,
                    RowTrailing::Actions,
                    &unknown_artist,
                    &track_actions,
                )
            },
            Message::QueueReorder,
        )
        .align(Align::Fill, Align::Start);
    #[cfg(test)]
    let card = card.on_placed(|at| Message::TestPlaced("playlist", at));
    let bottom = if selecting {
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

#[expect(
    clippy::too_many_arguments,
    reason = "row builder takes hoisted localized strings and per-row state directly"
)]
fn track_row(
    item: &QueueItem,
    index: usize,
    total: usize,
    active: bool,
    selected: bool,
    selecting: bool,
    trailing: RowTrailing,
    unknown_artist: &str,
    track_actions: &str,
) -> View<Message> {
    let id = item.id;
    let title = label(item.title.clone())
        .ellipsize()
        .align(Align::Start, Align::Center);
    let title = if active {
        title.font(Font::HEADING).color(paint::ACCENT_TEXT)
    } else {
        title
    };
    let artist = item.artist.as_deref().unwrap_or(unknown_artist).to_owned();
    let duration = item.duration.map(|duration| {
        let text = label(format_duration(duration))
            .font(Font::SMALL.tabular())
            .opacity(style::DIM);
        #[cfg(test)]
        let text = if trailing == RowTrailing::Actions {
            text
        } else {
            text.on_placed(|at| Message::TestPlaced("lifted-duration", at))
        };
        text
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
    let area = if selecting {
        area.on_press(Message::ToggleTrackSelected(id))
    } else {
        area.on_press_with(move |keys| pressed_with(id, keys))
            .on_double_click(Message::SelectTrack(id))
            .on_touch_press(Message::SelectTrack(id))
    };
    let check = selecting.then(|| {
        check(selected)
            .accessible_name(item.title.clone())
            .align(Align::Center, Align::Center)
            .on_press(Message::ToggleTrackSelected(id))
    });
    let trailing_view = match trailing {
        RowTrailing::Actions => Some(row_actions(id, index, total, track_actions)),
        RowTrailing::None => None,
        RowTrailing::BadgeClearance => Some(empty().min_size(BADGE_CLEARANCE, 0.0)),
    };
    let row_view = row![..check, drag_handle(), area, ..trailing_view]
        .spacing(8.0)
        .align(Align::Fill, Align::Center)
        .padding(Insets::xy(LIST_SIDES, 4.0))
        .min_size(0.0, row_height())
        .key(track_row_key(id));
    #[cfg(test)]
    let row_view = if trailing == RowTrailing::Actions {
        row_view.on_placed(move |at| Message::TestRowPlaced(id, at))
    } else {
        row_view.on_placed(|at| Message::TestPlaced("lifted-row", at))
    };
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

fn row_actions(id: u64, index: usize, total: usize, track_actions: &str) -> View<Message> {
    icon_button("view-more-symbolic", track_actions)
        .flat()
        .popover_align(Align::End)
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
        let Some(index) = pulse.queue.index_of(*id) else {
            return empty();
        };
        let total = pulse.queue.len();
        let current = pulse.queue.current().map(|item| item.id);
        let item = pulse.queue.items()[index].as_ref();
        let unknown_artist = tr!("unknown-artist");
        let trailing = if pulse.reorder.dragging_items().len() > 1 {
            RowTrailing::BadgeClearance
        } else {
            RowTrailing::None
        };
        track_row(
            item,
            index,
            total,
            current == Some(*id),
            pulse.is_selected(*id),
            pulse.selecting,
            trailing,
            &unknown_artist,
            "",
        )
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

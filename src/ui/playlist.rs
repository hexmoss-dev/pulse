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
/// Trailing space on lifted multi-row previews so durations clear the count badge.
const BADGE_CLEARANCE: f32 = 32.0;
/// Minimum digit slots reserved for track indices so 1..=999 playlists share
/// one right-aligned column width without shifting titles.
const TRACK_NUMBER_MIN_DIGITS: u32 = 3;
const TRACK_NUMBER_DIGIT_WIDTH: f32 = 8.0;
const TRACK_NUMBER_PAD: f32 = 4.0;
/// Measured two-line track row height at default text scale (excluding the
/// 1 px separator that `Reorder::lazy_card` adds to each slot estimate) so
/// lazy scroll extents match materialized rows without drift.
const TRACK_ROW_CONTENT_HEIGHT: f32 = 47.0;
const TRACK_ROW_SEPARATOR: f32 = 1.0;

/// Fixed width for the right-aligned tabular track number column of a queue
/// holding `total` items (at least 3 digits wide, widening for 1,000+ tracks).
pub fn track_number_width(total: usize) -> f32 {
    let digits = total.max(1).ilog10() + 1;
    let slots = digits.max(TRACK_NUMBER_MIN_DIGITS);
    slots as f32 * TRACK_NUMBER_DIGIT_WIDTH + TRACK_NUMBER_PAD
}

fn estimated_track_row_height() -> f32 {
    row_height().max(TRACK_ROW_CONTENT_HEIGHT)
}

/// Target scroll offset that centers `index` in a playlist of `total` rows
/// within the unobstructed scroll viewport (excluding `bottom_inset`).
pub fn playing_track_scroll_offset(
    index: usize,
    total: usize,
    bounds: Option<ScrollBounds>,
    bottom_inset: f32,
) -> f32 {
    if total == 0 || index == 0 {
        return 0.0;
    }
    let index = index.min(total - 1);
    let fallback_stride = estimated_track_row_height() + TRACK_ROW_SEPARATOR;
    let (stride, viewport) = match bounds {
        Some(b) if b.viewport > 0.0 && b.content > bottom_inset => {
            let card_height = (b.content - bottom_inset).max(fallback_stride);
            (card_height / total as f32, b.viewport)
        }
        _ => (fallback_stride, 0.0),
    };
    let row_center = (index as f32 + 0.5) * stride;
    let usable_viewport = (viewport - bottom_inset).max(stride);
    let raw = (row_center - usable_viewport * 0.5).max(0.0);
    match bounds {
        Some(b) if b.max_offset.is_finite() && b.max_offset >= 0.0 => raw.min(b.max_offset),
        _ => raw,
    }
}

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
pub struct TrackListMemo {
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

/// Presentation mode for the detached playlist window.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlaylistWindowMode {
    Detached,
    StandaloneNarrow,
    StandaloneWide,
}

/// Parameters for building the detached playlist window body inside its own
/// window context so full-bleed scroll insets follow toolbar and bottom-pill
/// measurements dynamically.
pub struct PlaylistWindowView {
    pub list: TrackListMemo,
    pub queue_len: usize,
    pub current_index: Option<usize>,
    pub top_inset: f32,
    pub bottom_clearance: f32,
    pub mode: PlaylistWindowMode,
    pub selecting: bool,
    pub selection_title: String,
    pub current_title: Option<String>,
    pub show_drop_halo: bool,
    pub scrolled: bool,
    pub scroll_request: Option<u64>,
    pub scroll_bounds: Option<ScrollBounds>,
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

#[derive(Clone, Copy, PartialEq, Eq)]
struct DockedHeaderKey {
    selecting: bool,
    selected_count: usize,
    queue_len: usize,
    has_current: bool,
}

#[derive(Clone)]
struct DockedHeaderMemo {
    key: DockedHeaderKey,
    #[cfg(test)]
    built: Rc<Cell<usize>>,
}

impl PartialEq for DockedHeaderMemo {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

fn build_docked_header(state: &DockedHeaderMemo) -> View<Message> {
    #[cfg(test)]
    state.built.set(state.built.get() + 1);
    let title = if state.key.selecting {
        tr!("playlist-selected-count", count = state.key.selected_count)
    } else {
        tr!("playlist-heading")
    };
    let has_items = state.key.queue_len > 0;
    let heading = col![
        label(title)
            .font(Font::HEADING)
            .ellipsize()
            .align(Align::Start, Align::Center),
        label(tr!("queue-track-count", count = state.key.queue_len))
            .font(Font::SMALL)
            .opacity(style::DIM)
            .align(Align::Start, Align::Center),
    ]
    .spacing(2.0)
    .expand_width();
    row![
        heading,
        jump_to_current_button(state.key.has_current),
        select_toggle_from(state.key.selecting, has_items, true),
        clear_button(has_items),
        icon_button("window-new-symbolic", tr!("action-detach-playlist"))
            .flat()
            .on_press(Message::SetPlaylistDetached(true)),
    ]
    .spacing(4.0)
    .align(Align::Fill, Align::Center)
    .padding(Insets::xy(LIST_SIDES + 4.0, 8.0))
    .cursor(Cursor::Grab)
    .draggable_internal(PLAYLIST_DRAG, drag_preview)
    .detaches(Message::DetachCarried)
    .into()
}

/// The playlist under the deck: its header, dragged off the window to detach
/// it, over its rows.
pub fn docked_panel(pulse: &Pulse, bottom_clearance: f32) -> View<Message> {
    let header = memo(
        DockedHeaderMemo {
            key: DockedHeaderKey {
                selecting: pulse.selecting,
                selected_count: pulse.selected_ids().len(),
                queue_len: pulse.queue.len(),
                has_current: pulse.queue.current_index().is_some(),
            },
            #[cfg(test)]
            built: Rc::clone(&pulse.test_docked_header_built),
        },
        build_docked_header,
    );
    col![header, docked_track_list(pulse, bottom_clearance)]
        .expand()
        .into()
}

/// The detached window's page: an opaque pinned header over scrolled rows that
/// clip below the header while flowing clear of any floating bottom pill.
pub fn playlist_window_content(spec: PlaylistWindowView, cx: &Context) -> View<Message> {
    let header = playlist_window_header(&spec);
    let below: View<Message> = if spec.queue_len == 0 {
        let bottom_pad = Insets {
            top: LIST_SIDES,
            right: LIST_SIDES,
            bottom: spec.bottom_clearance + LIST_SIDES,
            left: LIST_SIDES,
        };
        empty_playlist_label().margin(bottom_pad).into()
    } else {
        let bottom_inset = spec.bottom_clearance + LIST_SIDES;
        let card = memo(spec.list, build_track_card);
        let mut scroller = scroll(
            Axis::Down,
            card.margin(Insets {
                top: 0.0,
                right: LIST_SIDES,
                bottom: 0.0,
                left: LIST_SIDES,
            }),
        )
        .scroll_insets(0.0, bottom_inset)
        .on_scrolled_bounds(Message::PlaylistWindowScrollBounds);
        if let (Some(generation), Some(index)) = (spec.scroll_request, spec.current_index) {
            let offset = playing_track_scroll_offset(
                index,
                spec.queue_len,
                spec.scroll_bounds,
                bottom_inset,
            );
            scroller = scroller.scroll_to(offset, generation);
        }
        let scroller = scroller.expand();
        #[cfg(test)]
        let scroller = scroller.on_placed(|at| Message::TestPlaced("playlist-scroller", at));
        scroller.into()
    };
    let body: View<Message> = col![header, below].expand().into();
    let mut layers: Vec<View<Message>> = vec![body];
    if spec.show_drop_halo {
        layers.push(drop_halo(cx));
    }
    overlay(layers)
        .expand()
        .role(Role::Group)
        .accessible_name(tr!("playlist-heading"))
        .on_drop(dropped_on_playlist)
        .into()
}

fn playlist_header_lead(spec: &PlaylistWindowView) -> View<Message> {
    let count_text = tr!("queue-track-count", count = spec.queue_len);
    let wide = spec.mode == PlaylistWindowMode::StandaloneWide;
    if wide && spec.selecting {
        row![
            label(spec.selection_title.clone())
                .font(Font::HEADING)
                .ellipsize()
                .align(Align::Start, Align::Center),
            label("·")
                .font(Font::SMALL)
                .opacity(style::DIM)
                .align(Align::Start, Align::Center),
            label(count_text)
                .font(Font::SMALL)
                .opacity(style::DIM)
                .expand_width()
                .align(Align::Start, Align::Center),
        ]
        .spacing(6.0)
        .expand_width()
        .align(Align::Fill, Align::Center)
        .into()
    } else if wide && let Some(title) = &spec.current_title {
        row![
            label(title.clone())
                .font(Font::SMALL.weight(Weight::SEMI_BOLD))
                .ellipsize()
                .expand_width()
                .align(Align::Start, Align::Center),
            label(count_text)
                .font(Font::SMALL)
                .opacity(style::DIM)
                .align(Align::End, Align::Center),
        ]
        .spacing(8.0)
        .expand_width()
        .align(Align::Fill, Align::Center)
        .into()
    } else {
        label(count_text)
            .font(Font::SMALL)
            .opacity(style::DIM)
            .expand_width()
            .align(Align::Start, Align::Center)
            .into()
    }
}

fn playlist_window_header(spec: &PlaylistWindowView) -> View<Message> {
    let header = row![
        playlist_header_lead(spec),
        jump_to_current_button(spec.current_index.is_some()),
        clear_button(spec.queue_len > 0),
    ]
    .spacing(4.0)
    .align(Align::Fill, Align::Center)
    .padding(Insets::xy(LIST_SIDES + 4.0, 4.0));
    let header_row: View<Message> = if spec.mode == PlaylistWindowMode::Detached {
        header
            .cursor(Cursor::Grab)
            .draggable_internal(PLAYLIST_DRAG, drag_preview)
            .into()
    } else {
        header.into()
    };
    let header_row = header_row.margin(Insets {
        top: spec.top_inset,
        ..Insets::default()
    });
    let mut hairline = empty()
        .min_size(0.0, 1.0)
        .hidden_from_access()
        .key("playlist-header-hairline");
    if spec.scrolled && spec.queue_len > 0 {
        hairline = hairline.background(Paint::Foreground(style::LINE));
    }
    let band = col![header_row, hairline]
        .background(paint::WINDOW)
        .key("playlist-window-header");
    #[cfg(test)]
    let band = band.on_placed(|at| Message::TestPlaced("playlist-header", at));
    band.into()
}

fn empty_playlist_label() -> Label<Message> {
    label(tr!("queue-empty-description"))
        .opacity(style::DIM)
        .wrap()
        .centered()
        .align(Align::Center, Align::Center)
        .expand()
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
    select_toggle_from(pulse.selecting, !pulse.queue.is_empty(), flat)
}

fn select_toggle_from(selecting: bool, enabled: bool, flat: bool) -> Button<Message> {
    let button = icon_button("selection-mode-symbolic", tr!("action-select-tracks"))
        .active(selecting)
        .enabled(enabled)
        .on_press(Message::ToggleSelecting);
    if flat { button.flat() } else { button }
}

fn jump_to_current_button(enabled: bool) -> Button<Message> {
    icon_button("go-jump-symbolic", tr!("action-jump-to-current"))
        .flat()
        .enabled(enabled)
        .on_press(Message::ScrollToCurrentTrack)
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

pub fn track_list_memo(pulse: &Pulse) -> TrackListMemo {
    let key = TrackListKey {
        queue_rev: pulse.queue.revision(),
        current_id: pulse.queue.current().map(|item| item.id),
        selection_rev: pulse.selection_rev,
        selecting: pulse.selecting,
        drag_slot: drag_slot_key(&pulse.reorder),
        row_height_bits: estimated_track_row_height().to_bits(),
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

fn docked_track_list(pulse: &Pulse, bottom_clearance: f32) -> View<Message> {
    if pulse.queue.is_empty() {
        return empty_playlist_label()
            .margin(Insets {
                top: LIST_SIDES,
                right: LIST_SIDES,
                bottom: bottom_clearance + LIST_SIDES,
                left: LIST_SIDES,
            })
            .into();
    }
    let bottom_inset = bottom_clearance + LIST_SIDES;
    let mut scroller = scroll(
        Axis::Down,
        memo(track_list_memo(pulse), build_track_card).margin(Insets {
            top: 0.0,
            right: LIST_SIDES,
            bottom: 0.0,
            left: LIST_SIDES,
        }),
    )
    .scroll_insets(0.0, bottom_inset)
    .on_scrolled_bounds(Message::DockedPlaylistScrollBounds);
    if let (Some(generation), Some(index)) =
        (pulse.docked_scroll_request, pulse.queue.current_index())
    {
        let offset = playing_track_scroll_offset(
            index,
            pulse.queue.len(),
            pulse.docked_scroll_bounds,
            bottom_inset,
        );
        scroller = scroller.scroll_to(offset, generation);
    }
    let scroller = scroller.expand();
    #[cfg(test)]
    let scroller = scroller.on_placed(|at| Message::TestPlaced("docked-scroller", at));
    scroller.into()
}

fn build_track_card(data: &TrackListMemo) -> View<Message> {
    if data.items.is_empty() {
        return empty_playlist_label()
            .margin(Insets::all(LIST_SIDES))
            .into();
    }
    let items = Rc::clone(&data.items);
    let selected = Rc::clone(&data.selected);
    let total = items.len();
    let number_width = track_number_width(total);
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
                    number_width,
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
    card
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

fn track_number_label(index: usize, width: f32, active: bool) -> Label<Message> {
    let number = label((index + 1).to_string())
        .min_width(width)
        .align(Align::End, Align::Center);
    if active {
        number
            .font(Font::SMALL.weight(Weight::SEMI_BOLD).tabular())
            .color(paint::ACCENT_TEXT)
    } else {
        number.font(Font::SMALL.tabular()).opacity(style::DIM)
    }
}

fn track_duration_label(item: &QueueItem, trailing: RowTrailing) -> Option<Label<Message>> {
    item.duration.map(|duration| {
        let text = label(format_duration(duration))
            .font(Font::SMALL.tabular())
            .opacity(style::DIM);
        #[cfg(test)]
        let text = if trailing == RowTrailing::Actions {
            text
        } else {
            text.on_placed(|at| Message::TestPlaced("lifted-duration", at))
        };
        #[cfg(not(test))]
        let _ = trailing;
        text
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "row content helper takes hoisted localized artist and per-row state directly"
)]
fn track_row_area(
    item: &QueueItem,
    index: usize,
    number_width: f32,
    active: bool,
    selected: bool,
    selecting: bool,
    trailing: RowTrailing,
    unknown_artist: &str,
) -> View<Message> {
    let id = item.id;
    let number = track_number_label(index, number_width, active);
    #[cfg(test)]
    let number = if trailing == RowTrailing::Actions {
        number.on_placed(move |at| Message::TestNumberPlaced(id, at))
    } else {
        number
    };
    let title = label(item.title.clone())
        .ellipsize()
        .align(Align::Start, Align::Center);
    let title = if active {
        title.font(Font::HEADING).color(paint::ACCENT_TEXT)
    } else {
        title
    };
    let artist = item.artist.as_deref().unwrap_or(unknown_artist).to_owned();
    let track_info = col![
        title,
        label(artist)
            .font(Font::SMALL)
            .opacity(style::DIM)
            .ellipsize()
            .align(Align::Start, Align::Center),
    ]
    .spacing(2.0)
    .expand_width();
    #[cfg(test)]
    let track_info = if trailing == RowTrailing::Actions {
        track_info.on_placed(move |at| Message::TestTitlePlaced(id, at))
    } else {
        track_info
    };
    let duration = track_duration_label(item, trailing);
    let area = row![number, track_info, ..duration]
        .spacing(8.0)
        .expand_width()
        .align(Align::Fill, Align::Center)
        .accessible_name(item.title.clone())
        .selected(selected)
        .focusable(false)
        .cursor(Cursor::Pointer);
    // Choosing rows, a press of any kind chooses; otherwise a click selects,
    // a double click plays, and a tap plays at once.
    if selecting {
        area.on_press(Message::ToggleTrackSelected(id)).into()
    } else {
        area.on_press_with(move |keys| pressed_with(id, keys))
            .on_double_click(Message::SelectTrack(id))
            .on_touch_press(Message::SelectTrack(id))
            .into()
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
    number_width: f32,
    active: bool,
    selected: bool,
    selecting: bool,
    trailing: RowTrailing,
    unknown_artist: &str,
    track_actions: &str,
) -> View<Message> {
    let id = item.id;
    let area = track_row_area(
        item,
        index,
        number_width,
        active,
        selected,
        selecting,
        trailing,
        unknown_artist,
    );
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
            track_number_width(total),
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

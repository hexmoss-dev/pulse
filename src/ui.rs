//! View builders for Pulse: now-playing stage, audio graph (live spectrum +
//! interactive waveform seek bar), transport controls, volume bar, and queue panel.

use std::time::Duration;

use meridian_toolkit::{paint, prelude::*, style};

use crate::{
    DropState, HeightTier, Message, Pulse, StageLayout,
    queue::{QueueItem, RepeatMode},
    tr,
    waveform::WAVEFORM_BINS,
};

const COVER_SIDE_REGULAR: f32 = 184.0;
const COVER_SIDE_COMPACT: f32 = 72.0;
const COVER_SIDE_ULTRA: f32 = 48.0;
const COVER_RADIUS_REGULAR: f32 = 16.0;
const COVER_RADIUS_COMPACT: f32 = 10.0;
const COVER_RADIUS_ULTRA: f32 = 8.0;
const STAGE_MAX_WIDTH: f32 = 480.0;
const SPECTRUM_HEIGHT_REGULAR: f32 = 40.0;
const SPECTRUM_HEIGHT_COMPACT: f32 = 32.0;
const WAVEFORM_HEIGHT_REGULAR: f32 = 48.0;
const WAVEFORM_HEIGHT_COMPACT: f32 = 44.0;
const WAVEFORM_HEIGHT_ULTRA: f32 = 36.0;
const VOLUME_MAX_WIDTH: f32 = 260.0;
const VOLUME_SLIDER_MIN: f32 = 100.0;
const PANEL_PADDING: f32 = 14.0;
const PLACEHOLDER_BAR_LEVEL: f32 = 0.14;
const DROP_INSET: f32 = 8.0;

/// Builds the main page view (either the empty state or the active player stage).
pub fn page_content(pulse: &Pulse, cx: &Context) -> View<Message> {
    let layout = pulse.resolved_layout(cx);
    let body = match pulse.queue.current() {
        Some(track) => active_stage(pulse, track, layout),
        None => empty_view(),
    };
    let mut layers = vec![body];
    if pulse.drop_state == DropState::Hovering {
        layers.push(drop_halo(cx));
    }
    overlay(layers)
        .expand()
        .on_sized(Message::StageSized)
        .on_drop(|event| Some(dropped(event)))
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

fn empty_view() -> View<Message> {
    col![
        empty_state("audio-x-generic-symbolic", tr!("empty-queue-title"))
            .description(tr!("empty-queue-description"))
            .action(
                tr!("action-open-files"),
                Message::ChooseFiles { replace: true }
            ),
        button(tr!("action-open-folder"))
            .icon("folder-open-symbolic")
            .align(Align::Center, Align::Center)
            .on_press(Message::ChooseFolder { replace: true }),
    ]
    .spacing(12.0)
    .align(Align::Center, Align::Center)
    .center()
    .into()
}

fn active_stage(pulse: &Pulse, track: &QueueItem, layout: StageLayout) -> View<Message> {
    let (spacing, v_margin) = match layout.height_tier {
        HeightTier::Regular => (12.0, 12.0),
        HeightTier::Compact => (12.0, 10.0),
        HeightTier::UltraCompact => (8.0, 6.0),
    };
    let h_margin = if layout.compact_width { 16.0 } else { 24.0 };
    let header_items: Vec<View<Message>> = match layout.height_tier {
        HeightTier::Regular => vec![
            cover_card(pulse, COVER_SIDE_REGULAR, COVER_RADIUS_REGULAR, 64.0),
            track_headings(track, true),
        ],
        HeightTier::Compact => vec![
            row![
                cover_card(pulse, COVER_SIDE_COMPACT, COVER_RADIUS_COMPACT, 32.0),
                track_headings(track, false),
            ]
            .spacing(12.0)
            .align(Align::Fill, Align::Center)
            .into(),
        ],
        HeightTier::UltraCompact => vec![
            row![
                cover_card(pulse, COVER_SIDE_ULTRA, COVER_RADIUS_ULTRA, 22.0),
                track_headings(track, false),
            ]
            .spacing(10.0)
            .align(Align::Fill, Align::Center)
            .into(),
        ],
    };
    let stage = col![
        ..header_items,
        audio_graph(pulse, track, layout),
        transport_bar(pulse, layout),
        volume_bar(pulse),
    ]
    .spacing(spacing)
    .clamp(STAGE_MAX_WIDTH, STAGE_MAX_WIDTH)
    .margin(Insets::xy(h_margin, v_margin));
    col![empty().expand_height(), stage, empty().expand_height()]
        .expand()
        .into()
}

fn cover_card(pulse: &Pulse, side: f32, radius: f32, icon_size: f32) -> View<Message> {
    let inner: View<Message> = match pulse.current_cover() {
        Some(cover) => fitted_picture_bytes(cover.bytes.clone())
            .min_size(side, side)
            .max_width(side)
            .max_height(side),
        None => icon("audio-x-generic-symbolic", icon_size)
            .opacity(0.45)
            .center()
            .into(),
    };
    overlay([inner])
        .min_size(side, side)
        .max_width(side)
        .max_height(side)
        .radius(radius)
        .clip()
        .background(Paint::Foreground(0.06))
        .border(1.0, Paint::Foreground(style::LINE))
        .align(Align::Center, Align::Center)
        .into()
}

fn track_headings(track: &QueueItem, centered: bool) -> View<Message> {
    let subtitle = match (&track.artist, &track.album) {
        (Some(artist), Some(album)) => format!("{artist} · {album}"),
        (Some(artist), None) => artist.clone(),
        (None, Some(album)) => album.clone(),
        (None, None) => tr!("unknown-artist"),
    };
    let text_align = if centered { Align::Fill } else { Align::Start };
    let title_font = if centered { Font::TITLE } else { Font::HEADING };
    col![
        label(track.title.clone())
            .font(title_font)
            .ellipsize()
            .align(text_align, Align::Center),
        label(subtitle)
            .opacity(style::DIM)
            .ellipsize()
            .align(text_align, Align::Center),
    ]
    .spacing(4.0)
    .expand_width()
    .align(Align::Fill, Align::Center)
    .into()
}

fn audio_graph(pulse: &Pulse, track: &QueueItem, layout: StageLayout) -> View<Message> {
    let duration = pulse.current_duration(track);
    let position = pulse.displayed_position(duration);
    let progress = progress_fraction(position, duration);
    let (spectrum_h, waveform_h, gap) = match layout.height_tier {
        HeightTier::Regular => (Some(SPECTRUM_HEIGHT_REGULAR), WAVEFORM_HEIGHT_REGULAR, 6.0),
        HeightTier::Compact => (Some(SPECTRUM_HEIGHT_COMPACT), WAVEFORM_HEIGHT_COMPACT, 4.0),
        HeightTier::UltraCompact => (None, WAVEFORM_HEIGHT_ULTRA, 4.0),
    };

    let spectrum = spectrum_h.map(|height| {
        levels(&pulse.spectrum_handle)
            .spacing(2.0)
            .radius(2.0)
            .min_bar_height(2.0)
            .peak_markers(true)
            .color(paint::ACCENT)
            .no_track()
            .min_size(0.0, height)
            .accessible_name(tr!("spectrum-accessible-name"))
    });

    let waveform = waveform_seek_bar(
        pulse.current_waveform_segments(),
        progress,
        duration,
        waveform_h,
    );

    let times = row![
        label(format_duration(position))
            .font(Font::SMALL.tabular())
            .opacity(style::DIM),
        empty().expand_width(),
        label(format_duration(duration))
            .font(Font::SMALL.tabular())
            .opacity(style::DIM),
    ]
    .align(Align::Fill, Align::Center);

    col![..spectrum, waveform, times]
        .spacing(gap)
        .align(Align::Fill, Align::Center)
        .into()
}

/// Precomputes normalized vertical bar segments for a track's waveform bins.
pub fn waveform_segments(bins: &[f32]) -> Vec<Segment> {
    let count = bins.len().max(1);
    let mut segments = Vec::with_capacity(count * 2);
    for idx in 0..count {
        let level = bins
            .get(idx)
            .copied()
            .unwrap_or(PLACEHOLDER_BAR_LEVEL)
            .clamp(0.06, 1.0);
        let x = (idx as f32 + 0.5) / count as f32;
        let half = level * 0.44;
        segments.push(Segment::Move(x, 0.5 - half));
        segments.push(Segment::Line(x, 0.5 + half));
    }
    segments
}

/// Precomputes placeholder bar segments shown while a track's waveform decodes.
pub fn placeholder_waveform_segments() -> Vec<Segment> {
    let bins = [PLACEHOLDER_BAR_LEVEL; WAVEFORM_BINS];
    waveform_segments(&bins)
}

fn waveform_seek_bar(
    all_segments: &[Segment],
    progress: f32,
    duration: Duration,
    height: f32,
) -> View<Message> {
    let progress = progress.clamp(0.0, 1.0);
    let count = (all_segments.len() / 2).max(1);
    let count_f = count as f32;
    let split_bars = if progress * count_f < 0.5 {
        0
    } else {
        ((progress * count_f - 0.5).floor() as usize + 1).min(count)
    };
    let split = (split_bars * 2).min(all_segments.len());
    let played_segments = all_segments[..split].to_vec();
    let unplayed_segments = all_segments[split..].to_vec();
    let playhead = vec![Segment::Move(progress, 0.04), Segment::Line(progress, 0.96)];

    let layers = overlay![
        path(unplayed_segments, Trace::Line(2.5, Paint::Foreground(0.24))).expand(),
        path(played_segments, Trace::Line(2.5, paint::ACCENT)).expand(),
        path(playhead, Trace::Line(2.0, paint::ACCENT)).expand(),
    ]
    .min_size(0.0, height)
    .expand_width()
    .radius(8.0)
    .background(Paint::Foreground(0.04))
    .cursor(Cursor::Pointer)
    .role(Role::Slider)
    .accessible_name(tr!("waveform-accessible-name"))
    .accessible_progress(f64::from(progress), (0.0, 1.0));

    let seekable = !duration.is_zero();
    let view = layers.focusable(seekable).on_touch(move |touch| {
        if !seekable {
            return None;
        }
        if matches!(touch.phase, Phase::Canceled) {
            return Some(Message::CancelScrub);
        }
        let width = touch.width.max(1.0);
        let share = (touch.x / width).clamp(0.0, 1.0);
        let held = matches!(touch.phase, Phase::Down | Phase::Moved);
        Some(Message::Scrub(share, held))
    });
    #[cfg(test)]
    let view = view.on_placed(|at| Message::TestPlaced("waveform", at));
    view.into()
}

fn toggle_icon_button(
    icon_name: &str,
    label_text: String,
    active: bool,
    on_press: Message,
) -> View<Message> {
    icon_button(icon_name, label_text)
        .flat()
        .active(active)
        .on_press(on_press)
        .into()
}

fn transport_bar(pulse: &Pulse, layout: StageLayout) -> View<Message> {
    let shuffle_btn = toggle_icon_button(
        "media-playlist-shuffle-symbolic",
        tr!("action-shuffle"),
        pulse.queue.shuffle(),
        Message::ToggleShuffle,
    );

    let prev_btn = icon_button("media-skip-backward-symbolic", tr!("action-previous"))
        .flat()
        .enabled(pulse.can_step_previous())
        .on_press(Message::Previous);

    let (play_icon, play_label) = if pulse.is_playing() {
        ("media-playback-pause-symbolic", tr!("action-pause"))
    } else {
        ("media-playback-start-symbolic", tr!("action-play"))
    };
    let mut play_btn = icon_button(play_icon, play_label)
        .suggested()
        .on_press(Message::TogglePlayPause);
    if layout.height_tier != HeightTier::UltraCompact {
        play_btn = play_btn.large();
    }

    let next_btn = icon_button("media-skip-forward-symbolic", tr!("action-next"))
        .flat()
        .enabled(pulse.queue.can_go_next())
        .on_press(Message::Next);

    let repeat_btn = repeat_button(pulse.queue.repeat());

    let bar = row![shuffle_btn, prev_btn, play_btn, next_btn, repeat_btn]
        .spacing(if layout.compact_width { 8.0 } else { 12.0 })
        .align(Align::Center, Align::Center);
    #[cfg(test)]
    let bar = bar.on_placed(|at| Message::TestPlaced("transport", at));
    bar.into()
}

fn repeat_button(mode: RepeatMode) -> View<Message> {
    let (icon_name, title, active) = match mode {
        RepeatMode::Off => (
            "media-playlist-repeat-symbolic",
            tr!("action-repeat-off"),
            false,
        ),
        RepeatMode::Queue => (
            "media-playlist-repeat-symbolic",
            tr!("action-repeat-queue"),
            true,
        ),
        RepeatMode::One => (
            "media-playlist-repeat-song-symbolic",
            tr!("action-repeat-one"),
            true,
        ),
    };
    toggle_icon_button(icon_name, title, active, Message::CycleRepeat)
}

fn volume_bar(pulse: &Pulse) -> View<Message> {
    let effective = if pulse.muted { 0.0 } else { pulse.volume };
    let (vol_icon, mute_label) = if pulse.muted || pulse.volume <= 0.001 {
        ("audio-volume-muted-symbolic", tr!("action-unmute"))
    } else if pulse.volume < 0.34 {
        ("audio-volume-low-symbolic", tr!("action-mute"))
    } else if pulse.volume < 0.67 {
        ("audio-volume-medium-symbolic", tr!("action-mute"))
    } else {
        ("audio-volume-high-symbolic", tr!("action-mute"))
    };
    let bar = row![
        icon_button(vol_icon, mute_label)
            .flat()
            .on_press(Message::ToggleMute),
        slider(effective, Message::ScrubVolume)
            .min_width(VOLUME_SLIDER_MIN)
            .expand_width()
            .accessible_name(tr!("volume-accessible-name")),
    ]
    .spacing(8.0)
    .clamp(VOLUME_MAX_WIDTH, VOLUME_MAX_WIDTH)
    .align(Align::Center, Align::Center);
    #[cfg(test)]
    let bar = bar.on_placed(|at| Message::TestPlaced("volume", at));
    bar.into()
}

/// Builds the queue sidebar panel with drag-to-reorder handles, move/remove
/// controls, and clear/add actions.
pub fn queue_panel(pulse: &Pulse) -> View<Message> {
    let header = row![
        col![
            label(tr!("queue-heading"))
                .font(Font::HEADING)
                .align(Align::Start, Align::Center),
            label(tr!("queue-track-count", count = pulse.queue.len()))
                .font(Font::SMALL)
                .opacity(style::DIM)
                .align(Align::Start, Align::Center),
        ]
        .spacing(2.0)
        .expand_width(),
        icon_button("edit-clear-symbolic", tr!("action-clear-queue"))
            .flat()
            .enabled(!pulse.queue.is_empty())
            .on_press(Message::ClearQueue),
    ]
    .spacing(8.0)
    .align(Align::Fill, Align::Center)
    .margin(Insets {
        top: PANEL_PADDING,
        right: PANEL_PADDING,
        bottom: 0.0,
        left: PANEL_PADDING,
    });

    let list_body: View<Message> = if pulse.queue.is_empty() {
        empty_state("audio-x-generic-symbolic", tr!("empty-queue-title"))
            .description(tr!("queue-empty-description"))
            .center()
            .margin(Insets::x(PANEL_PADDING))
            .expand()
            .into()
    } else {
        let total = pulse.queue.len();
        let current_id = pulse.queue.current().map(|item| item.id);
        let rows: Vec<(u64, View<Message>)> = pulse
            .queue
            .items()
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let active = current_id == Some(item.id);
                (item.id, queue_row(item, idx, total, active))
            })
            .collect();
        let list_view = pulse
            .reorder
            .card(0, rows, Message::QueueReorder)
            .margin(Insets::x(PANEL_PADDING));
        scroll(Axis::Down, list_view).expand().into()
    };

    let footer = col![
        button(tr!("action-add-files"))
            .icon("list-add-symbolic")
            .expand_width()
            .on_press(Message::ChooseFiles { replace: false }),
        button(tr!("action-add-folder"))
            .icon("folder-open-symbolic")
            .expand_width()
            .on_press(Message::ChooseFolder { replace: false }),
    ]
    .spacing(8.0)
    .align(Align::Fill, Align::Start)
    .margin(Insets {
        top: 0.0,
        right: PANEL_PADDING,
        bottom: PANEL_PADDING,
        left: PANEL_PADDING,
    });
    #[cfg(test)]
    let footer = footer.on_placed(|at| Message::TestPlaced("queue-footer", at));

    col![header, list_body, footer]
        .spacing(12.0)
        .align(Align::Fill, Align::Fill)
        .expand()
        .into()
}

/// Renders one row of the queue (also reused by `Reorder::lifted` during drags).
pub fn queue_row(item: &QueueItem, index: usize, total: usize, active: bool) -> View<Message> {
    let title_label = if active {
        label(item.title.clone())
            .font(Font::HEADING)
            .color(paint::ACCENT_TEXT)
            .ellipsize()
            .align(Align::Start, Align::Center)
    } else {
        label(item.title.clone())
            .ellipsize()
            .align(Align::Start, Align::Center)
    };
    let artist_text = item.artist.clone().unwrap_or_else(|| tr!("unknown-artist"));
    let text_col = col![
        title_label,
        label(artist_text)
            .font(Font::SMALL)
            .opacity(style::DIM)
            .ellipsize()
            .align(Align::Start, Align::Center),
    ]
    .spacing(2.0)
    .expand_width();

    let duration_view = item.duration.map(|dur| {
        label(format_duration(dur))
            .font(Font::SMALL.tabular())
            .opacity(style::DIM)
    });

    let mut select_area = row![text_col, ..duration_view]
        .spacing(8.0)
        .expand_width()
        .align(Align::Fill, Align::Center)
        .accessible_name(item.title.clone())
        .on_press(Message::SelectTrack(item.id))
        .cursor(Cursor::Pointer);
    if index > 0 {
        select_area = select_area.shortcut("<Alt>Up", Message::MoveTrack(item.id, -1));
    }
    if index + 1 < total {
        select_area = select_area.shortcut("<Alt>Down", Message::MoveTrack(item.id, 1));
    }

    let mut row_view = row![
        drag_handle(),
        select_area,
        queue_row_actions(item.id, index, total),
    ]
    .spacing(4.0)
    .align(Align::Fill, Align::Center)
    .margin(Insets::xy(6.0, 6.0));
    if active {
        row_view = row_view.background(paint::ACCENT_SOFT);
    }
    row_view.into()
}

fn queue_row_actions(id: u64, index: usize, total: usize) -> View<Message> {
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

fn progress_fraction(position: Duration, duration: Duration) -> f32 {
    if duration.is_zero() {
        return 0.0;
    }
    (position.as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0)
}

fn dropped(event: DropEvent) -> Message {
    match event.phase {
        DropPhase::Over => Message::DropHover(true),
        DropPhase::Dropped(DropData::Files(uris)) => {
            let paths = uris
                .iter()
                .filter_map(|uri| crate::library::path_of(uri))
                .collect();
            Message::DropFiles(paths)
        }
        DropPhase::Left | DropPhase::Dropped(_) => Message::DropHover(false),
    }
}

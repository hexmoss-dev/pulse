//! View builders for Pulse: now-playing stage, audio graph (live spectrum +
//! interactive waveform seek bar), transport controls, volume bar, and queue panel.

use std::time::Duration;

use meridian_toolkit::{paint, prelude::*, style};

use crate::{
    Message, Pulse,
    queue::{QueueItem, RepeatMode},
    tr,
    waveform::WAVEFORM_BINS,
};

const COVER_SIDE: f32 = 184.0;
const COVER_RADIUS: f32 = 16.0;
const STAGE_MAX_WIDTH: f32 = 480.0;
const SPECTRUM_HEIGHT: f32 = 40.0;
const WAVEFORM_HEIGHT: f32 = 50.0;
const VOLUME_MAX_WIDTH: f32 = 260.0;
const VOLUME_SLIDER_MIN_WIDTH: f32 = 180.0;
const PANEL_PADDING: f32 = 14.0;
const PLACEHOLDER_BAR_LEVEL: f32 = 0.14;

/// Builds the main page view (either the empty state or the active player stage).
pub fn page_content(pulse: &Pulse) -> View<Message> {
    let body = match pulse.queue.current() {
        Some(track) => active_stage(pulse, track),
        None => empty_view(),
    };
    overlay([body])
        .expand()
        .drop_background(paint::ACCENT_SOFT)
        .drop_border(2.0, paint::ACCENT)
        .on_drop(dropped)
        .into()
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

fn active_stage(pulse: &Pulse, track: &QueueItem) -> View<Message> {
    let stage = col![
        cover_card(pulse),
        track_headings(track),
        audio_graph(pulse, track),
        transport_bar(pulse),
        volume_bar(pulse),
    ]
    .spacing(12.0)
    .align(Align::Center, Align::Center)
    .expand_width()
    .max_width(STAGE_MAX_WIDTH)
    .margin(Insets::xy(24.0, 12.0));
    let centered = col![stage].expand_width().align(Align::Fill, Align::Center);
    scroll(Axis::Down, centered).expand().into()
}

fn cover_card(pulse: &Pulse) -> View<Message> {
    let inner: View<Message> = match pulse.current_cover() {
        Some(cover) => fitted_picture_bytes(cover.bytes.clone())
            .min_size(COVER_SIDE, COVER_SIDE)
            .max_width(COVER_SIDE)
            .max_height(COVER_SIDE),
        None => icon("audio-x-generic-symbolic", 64.0)
            .opacity(0.45)
            .center()
            .into(),
    };
    overlay([inner])
        .min_size(COVER_SIDE, COVER_SIDE)
        .max_width(COVER_SIDE)
        .max_height(COVER_SIDE)
        .radius(COVER_RADIUS)
        .clip()
        .background(Paint::Foreground(0.06))
        .border(1.0, Paint::Foreground(style::LINE))
        .align(Align::Center, Align::Center)
        .into()
}

fn track_headings(track: &QueueItem) -> View<Message> {
    let subtitle = match (&track.artist, &track.album) {
        (Some(artist), Some(album)) => format!("{artist} · {album}"),
        (Some(artist), None) => artist.clone(),
        (None, Some(album)) => album.clone(),
        (None, None) => tr!("unknown-artist"),
    };
    col![
        label(track.title.clone())
            .font(Font::TITLE)
            .ellipsize()
            .align(Align::Center, Align::Center),
        label(subtitle)
            .opacity(style::DIM)
            .ellipsize()
            .align(Align::Center, Align::Center),
    ]
    .spacing(4.0)
    .align(Align::Fill, Align::Center)
    .into()
}

fn audio_graph(pulse: &Pulse, track: &QueueItem) -> View<Message> {
    let duration = pulse.current_duration(track);
    let position = pulse.displayed_position(duration);
    let progress = progress_fraction(position, duration);

    let spectrum = levels(&pulse.spectrum_handle)
        .spacing(2.0)
        .radius(2.0)
        .min_bar_height(2.0)
        .peak_markers(true)
        .color(paint::ACCENT)
        .no_track()
        .min_size(0.0, SPECTRUM_HEIGHT)
        .accessible_name(tr!("spectrum-accessible-name"));

    let waveform = waveform_seek_bar(pulse.current_waveform_bins(), progress, duration);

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

    col![spectrum, waveform, times]
        .spacing(6.0)
        .align(Align::Fill, Align::Center)
        .into()
}

fn waveform_seek_bar(bins: Option<&[f32]>, progress: f32, duration: Duration) -> View<Message> {
    let progress = progress.clamp(0.0, 1.0);
    let (played_segments, unplayed_segments) = build_waveform_segments(bins, progress);
    let playhead = vec![Segment::Move(progress, 0.04), Segment::Line(progress, 0.96)];

    let layers = overlay![
        path(unplayed_segments, Trace::Line(2.5, Paint::Foreground(0.24))).expand(),
        path(played_segments, Trace::Line(2.5, paint::ACCENT)).expand(),
        path(playhead, Trace::Line(2.0, paint::ACCENT)).expand(),
    ]
    .min_size(0.0, WAVEFORM_HEIGHT)
    .expand_width()
    .radius(8.0)
    .background(Paint::Foreground(0.04))
    .cursor(Cursor::Pointer)
    .role(Role::Slider)
    .accessible_name(tr!("waveform-accessible-name"))
    .accessible_progress(f64::from(progress), (0.0, 1.0));

    let seekable = !duration.is_zero();
    layers
        .on_touch(move |touch| {
            if !seekable {
                return None;
            }
            let width = touch.width.max(1.0);
            let share = (touch.x / width).clamp(0.0, 1.0);
            let held = matches!(touch.phase, Phase::Down | Phase::Moved);
            Some(Message::Scrub(share, held))
        })
        .into()
}

fn build_waveform_segments(bins: Option<&[f32]>, progress: f32) -> (Vec<Segment>, Vec<Segment>) {
    let count = bins.map_or(WAVEFORM_BINS, <[f32]>::len).max(1);
    let mut played = Vec::with_capacity(count * 2);
    let mut unplayed = Vec::with_capacity(count * 2);
    for idx in 0..count {
        let level = bins
            .and_then(|slice| slice.get(idx).copied())
            .unwrap_or(PLACEHOLDER_BAR_LEVEL)
            .clamp(0.06, 1.0);
        let x = (idx as f32 + 0.5) / count as f32;
        let half = level * 0.44;
        let target = if x <= progress {
            &mut played
        } else {
            &mut unplayed
        };
        target.push(Segment::Move(x, 0.5 - half));
        target.push(Segment::Line(x, 0.5 + half));
    }
    (played, unplayed)
}

fn transport_bar(pulse: &Pulse) -> View<Message> {
    let shuffle_btn = {
        let btn = icon_button("media-playlist-shuffle-symbolic", tr!("action-shuffle"))
            .on_press(Message::ToggleShuffle);
        if pulse.queue.shuffle() {
            btn.suggested()
        } else {
            btn.flat()
        }
    };

    let prev_btn = icon_button("media-skip-backward-symbolic", tr!("action-previous"))
        .flat()
        .enabled(pulse.can_step_previous())
        .on_press(Message::Previous);

    let (play_icon, play_label) = if pulse.is_playing() {
        ("media-playback-pause-symbolic", tr!("action-pause"))
    } else {
        ("media-playback-start-symbolic", tr!("action-play"))
    };
    let play_btn = icon_button(play_icon, play_label)
        .large()
        .suggested()
        .on_press(Message::TogglePlayPause);

    let next_btn = icon_button("media-skip-forward-symbolic", tr!("action-next"))
        .flat()
        .enabled(pulse.queue.can_go_next())
        .on_press(Message::Next);

    let repeat_btn = repeat_button(pulse.queue.repeat());

    row![shuffle_btn, prev_btn, play_btn, next_btn, repeat_btn]
        .spacing(12.0)
        .align(Align::Center, Align::Center)
        .into()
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
    let btn = icon_button(icon_name, title).on_press(Message::CycleRepeat);
    if active {
        btn.suggested().into()
    } else {
        btn.flat().into()
    }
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
    row![
        icon_button(vol_icon, mute_label)
            .flat()
            .on_press(Message::ToggleMute),
        slider(effective, Message::ScrubVolume)
            .min_size(VOLUME_SLIDER_MIN_WIDTH, 0.0)
            .expand_width()
            .accessible_name(tr!("volume-accessible-name")),
    ]
    .spacing(8.0)
    .min_size(VOLUME_MAX_WIDTH, 0.0)
    .max_width(VOLUME_MAX_WIDTH)
    .align(Align::Center, Align::Center)
    .into()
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
    .align(Align::Fill, Align::Center);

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

    let list_view = pulse.reorder.card(0, rows, Message::QueueReorder);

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
    .align(Align::Fill, Align::Start);

    let content = col![header, list_view, footer]
        .spacing(12.0)
        .align(Align::Fill, Align::Start)
        .margin(Insets::all(PANEL_PADDING));

    scroll(Axis::Down, content).expand().into()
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
    .expand_width()
    .on_press(Message::SelectTrack(item.id))
    .cursor(Cursor::Pointer);

    let duration_view = item.duration.map(|dur| {
        label(format_duration(dur))
            .font(Font::SMALL.tabular())
            .opacity(style::DIM)
    });

    let mut row_view = row![
        drag_handle(),
        text_col,
        ..duration_view,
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

fn dropped(event: DropEvent) -> Option<Message> {
    match event.phase {
        DropPhase::Dropped(DropData::Files(uris)) => {
            let paths = uris
                .iter()
                .filter_map(|uri| crate::library::path_of(uri))
                .collect();
            Some(Message::OpenPaths {
                paths,
                replace: false,
            })
        }
        _ => None,
    }
}

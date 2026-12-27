//! The player deck: the track playing, a live spectrum over the whole-track
//! waveform seek bar, transport, and volume, compact at every window size.

#[cfg(test)]
use std::cell::Cell;
use std::{rc::Rc, sync::Arc, time::Duration};

use meridian_toolkit::{paint, prelude::*, style};

use super::format_duration;
use crate::{
    Message, Pulse,
    queue::{QueueItem, RepeatMode},
    tr,
    waveform::WAVEFORM_BINS,
};

const COVER_SIDE: f32 = 60.0;
const COVER_RADIUS: f32 = 12.0;
const COVER_ICON: f32 = 28.0;
const SUBTITLE_ROW_HEIGHT: f32 = 20.0;
const SPECTRUM_HEIGHT: f32 = 24.0;
const WAVEFORM_HEIGHT: f32 = 28.0;
const AUDIO_GRAPH_SPACING: f32 = 4.0;
/// Narrower windows stack the volume row under the transport row: side by
/// side they take six buttons, the gap between them, the shortest slider, and
/// the deck's sides.
const CONTROLS_WRAP_WIDTH: f32 = 420.0;
const VOLUME_SLIDER_MIN: f32 = 96.0;
const TRANSPORT_SPACING: f32 = 4.0;
const DECK_SIDES: f32 = 16.0;
const PLACEHOLDER_BAR_LEVEL: f32 = 0.14;

/// The deck, reporting its height so the main window fits it while the
/// playlist is not docked.
pub fn deck(pulse: &Pulse, cx: &Context) -> View<Message> {
    let stacked = cx
        .size()
        .is_some_and(|(width, _)| width < CONTROLS_WRAP_WIDTH);
    let content = match pulse.queue.current_rc() {
        Some(track) => track_deck(pulse, &track, stacked),
        None => empty_deck(),
    };
    let deck = col![content]
        .align(Align::Fill, Align::Start)
        .on_sized(|_, height| Message::DeckSized(height));
    #[cfg(test)]
    let deck = deck.on_placed(|at| Message::TestPlaced("deck", at));
    deck.into()
}

fn empty_deck() -> View<Message> {
    col![
        empty_state("audio-x-generic-symbolic", tr!("empty-queue-title"))
            .description(tr!("empty-queue-description"))
            .action(
                tr!("action-open-files"),
                Message::ChooseFiles { replace: true }
            )
            .no_expand(),
        button(tr!("action-open-folder"))
            .icon("folder-open-symbolic")
            .align(Align::Center, Align::Center)
            .on_press(Message::ChooseFolder { replace: true }),
    ]
    .spacing(12.0)
    .align(Align::Fill, Align::Center)
    .margin(Insets::xy(DECK_SIDES, 24.0))
    .into()
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct NowPlayingKey {
    track_id: u64,
    queue_rev: u64,
    cover_hash: Option<u64>,
    stop_after_current: bool,
}

#[derive(Clone)]
struct NowPlayingMemo {
    key: NowPlayingKey,
    track: Rc<QueueItem>,
    cover_bytes: Option<Arc<[u8]>>,
    #[cfg(test)]
    built: Rc<Cell<usize>>,
}

impl PartialEq for NowPlayingMemo {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct WaveformBarsKey {
    segments_ptr: usize,
    segments_len: usize,
    split_bars: usize,
}

#[derive(Clone)]
struct WaveformBarsMemo {
    key: WaveformBarsKey,
    segments: Rc<[Segment]>,
    #[cfg(test)]
    built: Rc<Cell<usize>>,
}

impl PartialEq for WaveformBarsMemo {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "memo key mirrors independent transport and volume button states"
)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct ControlsKey {
    stacked: bool,
    is_playing: bool,
    shuffle: bool,
    can_step_previous: bool,
    can_go_next: bool,
    repeat: RepeatMode,
    stop_after_current: bool,
    muted: bool,
    volume_bits: u32,
}

#[derive(Clone)]
struct ControlsMemo {
    key: ControlsKey,
    #[cfg(test)]
    built: Rc<Cell<usize>>,
}

impl PartialEq for ControlsMemo {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

fn track_deck(pulse: &Pulse, track: &Rc<QueueItem>, stacked: bool) -> View<Message> {
    let controls_memo = ControlsMemo {
        key: ControlsKey {
            stacked,
            is_playing: pulse.is_playing(),
            shuffle: pulse.queue.shuffle(),
            can_step_previous: pulse.can_step_previous(),
            can_go_next: pulse.queue.can_go_next(),
            repeat: pulse.queue.repeat(),
            stop_after_current: pulse.stop_after_current,
            muted: pulse.muted,
            volume_bits: pulse.volume.to_bits(),
        },
        #[cfg(test)]
        built: Rc::clone(&pulse.test_controls_built),
    };
    let current_cover = pulse.current_cover();
    let cover_hash = current_cover.and_then(|_| {
        pulse
            .covers
            .get(&track.path)
            .map(|cover| cover.content_hash)
    });
    let now_playing_memo = NowPlayingMemo {
        key: NowPlayingKey {
            track_id: track.id,
            queue_rev: pulse.queue.revision(),
            cover_hash,
            stop_after_current: pulse.stop_after_current,
        },
        track: Rc::clone(track),
        cover_bytes: current_cover.map(Arc::clone),
        #[cfg(test)]
        built: Rc::clone(&pulse.test_now_playing_built),
    };
    col![
        memo(now_playing_memo, build_now_playing),
        audio_graph(pulse, track),
        memo(controls_memo, build_controls),
    ]
    .spacing(12.0)
    .padding(Insets {
        top: 4.0,
        right: DECK_SIDES,
        bottom: DECK_SIDES,
        left: DECK_SIDES,
    })
    .into()
}

fn build_controls(state: &ControlsMemo) -> View<Message> {
    #[cfg(test)]
    state.built.set(state.built.get() + 1);
    let key = state.key;
    if key.stacked {
        col![
            transport_bar(key).align(Align::Center, Align::Center),
            volume_bar(key),
        ]
        .spacing(8.0)
        .align(Align::Fill, Align::Center)
        .into()
    } else {
        row![transport_bar(key), volume_bar(key).expand_width()]
            .spacing(12.0)
            .align(Align::Fill, Align::Center)
            .into()
    }
}

fn build_now_playing(state: &NowPlayingMemo) -> View<Message> {
    #[cfg(test)]
    state.built.set(state.built.get() + 1);
    let track = &state.track;
    let subtitle = match (&track.artist, &track.album) {
        (Some(artist), Some(album)) => format!("{artist} · {album}"),
        (Some(artist), None) => artist.clone(),
        (None, Some(album)) => album.clone(),
        (None, None) => tr!("unknown-artist"),
    };
    let armed = state.key.stop_after_current.then(|| {
        let pill =
            badge(tr!("stop-after-badge"), BadgeKind::Accent).align(Align::End, Align::Center);
        #[cfg(test)]
        let pill = pill.on_placed(|at| Message::TestPlaced("stop-after-badge", at));
        pill
    });
    let subtitle_row = row![
        label(subtitle)
            .opacity(style::DIM)
            .ellipsize()
            .expand_width()
            .align(Align::Start, Align::Center),
        ..armed,
    ]
    .spacing(8.0)
    .min_size(0.0, SUBTITLE_ROW_HEIGHT)
    .align(Align::Fill, Align::Center);
    let now_playing = row![
        cover_card(state.cover_bytes.as_ref()),
        col![
            label(track.title.clone())
                .font(Font::HEADING)
                .ellipsize()
                .align(Align::Start, Align::Center),
            subtitle_row,
        ]
        .spacing(4.0)
        .expand_width()
        .align(Align::Fill, Align::Center),
    ]
    .spacing(12.0)
    .align(Align::Fill, Align::Center);
    #[cfg(test)]
    let now_playing = now_playing.on_placed(|at| Message::TestPlaced("now-playing", at));
    now_playing.into()
}

fn cover_card(cover_bytes: Option<&Arc<[u8]>>) -> View<Message> {
    let inner: View<Message> = match cover_bytes {
        Some(bytes) => fitted_picture_bytes(Arc::clone(bytes))
            .min_size(COVER_SIDE, COVER_SIDE)
            .max_width(COVER_SIDE)
            .max_height(COVER_SIDE),
        None => icon("audio-x-generic-symbolic", COVER_ICON)
            .opacity(0.45)
            .hidden_from_access()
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
    #[cfg(test)]
    let spectrum = spectrum.on_placed(|at| Message::TestPlaced("spectrum", at));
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
    let graph = col![
        spectrum,
        waveform_seek_bar(
            pulse.current_waveform_segments(),
            progress,
            duration,
            #[cfg(test)]
            Rc::clone(&pulse.test_waveform_bars_built),
        ),
        times,
    ]
    .spacing(AUDIO_GRAPH_SPACING)
    .align(Align::Fill, Align::Center);
    #[cfg(test)]
    let graph = graph.on_placed(|at| Message::TestPlaced("audio-graph", at));
    graph.into()
}

/// Precomputes normalized vertical bar segments for a track's waveform bins.
pub fn waveform_segments(bins: &[f32]) -> Rc<[Segment]> {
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
    Rc::from(segments)
}

/// Precomputes placeholder bar segments shown while a track's waveform decodes.
pub fn placeholder_waveform_segments() -> Rc<[Segment]> {
    let bins = [PLACEHOLDER_BAR_LEVEL; WAVEFORM_BINS];
    waveform_segments(&bins)
}

fn build_waveform_bars(state: &WaveformBarsMemo) -> View<Message> {
    #[cfg(test)]
    state.built.set(state.built.get() + 1);
    let split = (state.key.split_bars * 2).min(state.segments.len());
    let played_segments = state.segments[..split].to_vec();
    let unplayed_segments = state.segments[split..].to_vec();
    overlay![
        path(unplayed_segments, Trace::Line(2.5, Paint::Foreground(0.24))).expand(),
        path(played_segments, Trace::Line(2.5, paint::ACCENT)).expand(),
    ]
    .expand()
    .into()
}

fn waveform_seek_bar(
    all_segments: Rc<[Segment]>,
    progress: f32,
    duration: Duration,
    #[cfg(test)] bars_built: Rc<Cell<usize>>,
) -> View<Message> {
    let progress = progress.clamp(0.0, 1.0);
    let count = (all_segments.len() / 2).max(1);
    let count_f = count as f32;
    let split_bars = if progress * count_f < 0.5 {
        0
    } else {
        ((progress * count_f - 0.5).floor() as usize + 1).min(count)
    };
    let bars_memo = WaveformBarsMemo {
        key: WaveformBarsKey {
            segments_ptr: all_segments.as_ptr() as usize,
            segments_len: all_segments.len(),
            split_bars,
        },
        segments: all_segments,
        #[cfg(test)]
        built: bars_built,
    };
    let playhead = vec![Segment::Move(progress, 0.04), Segment::Line(progress, 0.96)];

    let layers = overlay![
        memo(bars_memo, build_waveform_bars),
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
    let view = layers
        .focusable(seekable)
        .on_key(move |keystroke| {
            if !seekable || !keystroke.pressed {
                return None;
            }
            match keystroke.keysym {
                Keysym::Home => Some(Message::Scrub(0.0, false)),
                Keysym::End => Some(Message::Scrub(1.0, false)),
                _ => None,
            }
        })
        .on_touch(move |touch| {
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

fn transport_bar(key: ControlsKey) -> View<Message> {
    let (play_icon, play_label) = if key.is_playing {
        ("media-playback-pause-symbolic", tr!("action-pause"))
    } else {
        ("media-playback-start-symbolic", tr!("action-play"))
    };
    let bar = row![
        toggle_icon_button(
            "media-playlist-shuffle-symbolic",
            tr!("action-shuffle"),
            key.shuffle,
            Message::ToggleShuffle,
        ),
        icon_button("media-skip-backward-symbolic", tr!("action-previous"))
            .flat()
            .enabled(key.can_step_previous)
            .on_press(Message::Previous),
        icon_button(play_icon, play_label)
            .suggested()
            .large()
            .on_press(Message::TogglePlayPause),
        icon_button("media-skip-forward-symbolic", tr!("action-next"))
            .flat()
            .enabled(key.can_go_next)
            .on_press(Message::Next),
        repeat_button(key.repeat),
        toggle_icon_button(
            "media-playback-stop-symbolic",
            tr!("action-stop-after-current"),
            key.stop_after_current,
            Message::ToggleStopAfterCurrent,
        ),
    ]
    .spacing(TRANSPORT_SPACING)
    .align(Align::Start, Align::Center);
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

fn volume_bar(key: ControlsKey) -> View<Message> {
    let volume = f32::from_bits(key.volume_bits);
    let effective = if key.muted { 0.0 } else { volume };
    let (vol_icon, mute_label) = if key.muted || volume <= 0.001 {
        ("audio-volume-muted-symbolic", tr!("action-unmute"))
    } else if volume < 0.34 {
        ("audio-volume-low-symbolic", tr!("action-mute"))
    } else if volume < 0.67 {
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
    .align(Align::Fill, Align::Center);
    #[cfg(test)]
    let bar = bar.on_placed(|at| Message::TestPlaced("volume", at));
    bar.into()
}

fn progress_fraction(position: Duration, duration: Duration) -> f32 {
    if duration.is_zero() {
        return 0.0;
    }
    (position.as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0)
}

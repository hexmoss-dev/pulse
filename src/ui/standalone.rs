//! Compact transport and scrubbable timeline controls shown in the detached
//! playlist window once the main mini player window is hidden.

use std::time::Duration;

use meridian_toolkit::{prelude::*, style};

use super::format_duration;
use crate::{Message, Pulse, tr};

/// Detached playlist width at or above which transport controls and the seek
/// timeline sit in the floating top toolbar instead of a floating bottom pill.
pub const STANDALONE_WIDE_WIDTH: f32 = 680.0;
const TOOLBAR_SLIDER_MIN: f32 = 120.0;
const NARROW_PILL_MAX_WIDTH: f32 = 460.0;

#[derive(Clone)]
pub struct StandalonePlayback {
    pub is_playing: bool,
    pub can_step_previous: bool,
    pub can_go_next: bool,
    pub title: Option<String>,
    pub position: Duration,
    pub duration: Duration,
}

impl StandalonePlayback {
    pub fn of(pulse: &Pulse) -> Self {
        let current = pulse.queue.current();
        let duration = current.map_or(Duration::ZERO, |track| pulse.current_duration(track));
        let position = pulse.displayed_position(duration);
        Self {
            is_playing: pulse.is_playing(),
            can_step_previous: pulse.can_step_previous(),
            can_go_next: pulse.queue.can_go_next(),
            title: current.map(|track| track.title.clone()),
            position,
            duration,
        }
    }

    fn has_tracks(&self) -> bool {
        self.title.is_some()
    }

    fn progress(&self) -> f32 {
        if self.duration.is_zero() {
            return 0.0;
        }
        (self.position.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
    }

    fn seekable(&self) -> bool {
        self.has_tracks() && !self.duration.is_zero()
    }

    fn transport_buttons(&self) -> [Button<Message>; 3] {
        let (play_icon, play_label) = if self.is_playing {
            ("media-playback-pause-symbolic", tr!("action-pause"))
        } else {
            ("media-playback-start-symbolic", tr!("action-play"))
        };
        [
            icon_button("media-skip-backward-symbolic", tr!("action-previous"))
                .enabled(self.can_step_previous)
                .on_press(Message::Previous),
            icon_button(play_icon, play_label)
                .suggested()
                .enabled(self.has_tracks())
                .on_press(Message::TogglePlayPause),
            icon_button("media-skip-forward-symbolic", tr!("action-next"))
                .enabled(self.can_go_next)
                .on_press(Message::Next),
        ]
    }

    fn timeline_row(&self, min_slider_width: Option<f32>) -> View<Message> {
        let seek = slider(self.progress(), Message::Scrub)
            .expand_width()
            .enabled(self.seekable())
            .accessible_name(tr!("waveform-accessible-name"));
        let seek = match min_slider_width {
            Some(width) => seek.min_width(width),
            None => seek,
        };
        row![
            label(format_duration(self.position))
                .font(Font::SMALL.tabular())
                .opacity(style::DIM),
            seek,
            label(format_duration(self.duration))
                .font(Font::SMALL.tabular())
                .opacity(style::DIM),
        ]
        .spacing(8.0)
        .align(Align::Fill, Align::Center)
        .into()
    }

    /// Slim transport buttons placed in the floating top toolbar's leading
    /// capsule on wide standalone playlist windows.
    pub fn toolbar_transport(&self) -> [Button<Message>; 3] {
        self.transport_buttons()
    }

    /// Compact scrubbable timeline pill placed in the floating top toolbar's
    /// middle lane on wide standalone playlist windows.
    pub fn toolbar_timeline(&self) -> View<Message> {
        let timeline = pill(self.timeline_row(Some(TOOLBAR_SLIDER_MIN)), Insets::x(12.0));
        #[cfg(test)]
        let timeline =
            timeline.on_placed(|at| Message::TestPlaced("standalone-toolbar-timeline", at));
        timeline
    }

    /// Floating glass bottom pill holding the scrubbable timeline, track title,
    /// and transport buttons on narrow standalone playlist windows.
    pub fn narrow_bottom_bar(&self) -> View<Message> {
        let timeline = self.timeline_row(None);
        let [prev, play_pause, next] = self.transport_buttons();
        let transport = row![prev.flat().small(), play_pause.small(), next.flat().small()]
            .spacing(4.0)
            .align(Align::Center, Align::Center);
        let controls: View<Message> = match &self.title {
            Some(title) => row![
                label(title.clone())
                    .font(Font::SMALL.weight(Weight::SEMI_BOLD))
                    .ellipsize()
                    .expand_width()
                    .align(Align::Start, Align::Center),
                transport,
            ]
            .spacing(8.0)
            .align(Align::Fill, Align::Center)
            .into(),
            None => transport.align(Align::Center, Align::Center).into(),
        };
        let card = floating_surface(
            col![timeline, controls]
                .spacing(4.0)
                .align(Align::Fill, Align::Center),
            Insets::xy(14.0, 8.0),
        )
        .role(Role::Group)
        .accessible_name(tr!("standalone-controls-accessible-name"))
        .clamp(NARROW_PILL_MAX_WIDTH, NARROW_PILL_MAX_WIDTH)
        .align(Align::Fill, Align::End);
        #[cfg(test)]
        let card = card.on_placed(|at| Message::TestPlaced("standalone-bottom-pill", at));
        overlay![card]
            .expand_width()
            .key("standalone-bottom-bar")
            .into()
    }
}

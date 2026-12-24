//! Main window sizing around the docked or detached playlist, and drag-hover state.

use meridian_toolkit::prelude::*;

use crate::{DEFAULT_WINDOW_SIZE, Pulse};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DropState {
    #[default]
    Idle,
    Hovering,
}

impl Pulse {
    pub(crate) fn playlist_docked(&self) -> bool {
        self.playlist_visible && !self.playlist_detached
    }

    pub(crate) fn playlist_window_open(&self) -> bool {
        self.playlist_visible && self.playlist_detached && !self.quitting
    }

    /// Height of the main window showing the deck alone, once the deck was laid out.
    pub(crate) fn compact_height(&self) -> Option<u32> {
        self.deck_height
            .map(|deck| (self.toolbar_height.get() + deck).ceil() as u32)
    }

    pub(crate) fn set_playlist_mode(&mut self, visible: bool, detached: bool) -> bool {
        if (self.playlist_visible, self.playlist_detached) == (visible, detached) {
            return false;
        }
        let was_docked = self.playlist_docked();
        self.playlist_visible = visible;
        self.playlist_detached = detached;
        self.reorder.cancel();
        if self.playlist_docked() != was_docked {
            self.fit_main_window();
        }
        self.persist_state();
        true
    }

    /// Grows the main window to the remembered playlist height while the
    /// playlist is docked, else shrinks it to the height the deck takes.
    fn fit_main_window(&self) {
        let width = self
            .window_size
            .map_or(0, |(width, _)| width.round() as u32);
        let height = if self.playlist_docked() {
            self.expanded_height.unwrap_or(DEFAULT_WINDOW_SIZE.1)
        } else {
            self.compact_height().unwrap_or(0)
        };
        self.sender.resize(width, height);
    }

    pub(crate) fn apply_deck_sized(&mut self, height: f32) -> bool {
        if !height.is_finite() || self.deck_height == Some(height) {
            return false;
        }
        self.deck_height = Some(height);
        if self.playlist_docked() {
            return false;
        }
        if self.window_size.is_some() {
            self.fit_main_window();
        }
        true
    }

    pub(crate) fn apply_window_changed(&mut self, geometry: &WindowGeometry) -> bool {
        let was = self.suspended.replace(geometry.state.suspended);
        if was != geometry.state.suspended {
            self.update_spectrum_driver();
        }
        if !geometry.width.is_finite()
            || !geometry.height.is_finite()
            || geometry.width <= 0.0
            || geometry.height <= 0.0
        {
            return false;
        }
        self.window_size = Some((geometry.width, geometry.height));
        let sized_by_person = !geometry.state.maximized && !geometry.state.fullscreen;
        // A frame still at the deck's height comes before the window grew to
        // show the docked playlist, so it is not the playlist's height.
        let taller_than_deck = self
            .compact_height()
            .is_none_or(|compact| geometry.height > compact as f32);
        if self.playlist_docked() && sized_by_person && taller_than_deck {
            self.expanded_height = Some(geometry.height.round() as u32);
        }
        false
    }
}

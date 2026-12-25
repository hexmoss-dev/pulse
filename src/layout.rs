//! Main window sizing around the docked or detached playlist, and drag-hover state.

use meridian_toolkit::prelude::*;

use crate::{DEFAULT_WINDOW_SIZE, MIN_WINDOW_WIDTH, PendingConfirm, Pulse};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DropState {
    #[default]
    Idle,
    HoveringPlayer,
    HoveringPlaylist,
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

    fn docked_height_cap(&self) -> u32 {
        DEFAULT_WINDOW_SIZE
            .1
            .max(self.compact_height().unwrap_or(0))
    }

    /// Minimum size of the main window: matches `main_window_max_size` in both
    /// compact and docked floating modes so the compositor disables edge resize
    /// and maximizing, while keeping the height floor at the deck when
    /// constrained.
    pub(crate) fn main_window_min_size(&self) -> (u32, u32) {
        let compact = self.compact_height().unwrap_or(0);
        if self.window_constrained {
            (MIN_WINDOW_WIDTH, compact)
        } else if self.playlist_docked() {
            (DEFAULT_WINDOW_SIZE.0, self.docked_height_cap())
        } else {
            (DEFAULT_WINDOW_SIZE.0, compact)
        }
    }

    /// Maximum size of the main window: width stays fixed at 360 px; height
    /// locks to the deck when compact and to the fixed docked height while the
    /// playlist is docked, and stays unbounded when constrained.
    pub(crate) fn main_window_max_size(&self) -> (u32, u32) {
        let height = if self.window_constrained {
            0
        } else if self.playlist_docked() {
            self.docked_height_cap()
        } else {
            self.compact_height().unwrap_or(0)
        };
        (DEFAULT_WINDOW_SIZE.0, height)
    }

    pub(crate) fn set_playlist_mode(&mut self, visible: bool, detached: bool) -> bool {
        if (self.playlist_visible, self.playlist_detached) == (visible, detached) {
            return false;
        }
        let was_docked = self.playlist_docked();
        self.playlist_visible = visible;
        self.playlist_detached = detached;
        self.reorder.cancel();
        if !visible {
            self.clear_selection_state();
            if matches!(self.pending_confirm, Some(PendingConfirm::RemoveTracks(_))) {
                self.pending_confirm = None;
            }
        }
        if !self.playlist_window_open() {
            if self.drop_state == DropState::HoveringPlaylist {
                self.drop_state = DropState::Idle;
            }
            self.confirm_in_playlist_window = false;
        }
        if self.playlist_docked() != was_docked && !self.window_constrained {
            self.fit_main_window();
        }
        self.persist_state();
        true
    }

    /// Grows the main window to the fixed docked height while the playlist is
    /// docked, else shrinks it to the height the deck takes.
    fn fit_main_window(&self) {
        let width = DEFAULT_WINDOW_SIZE.0;
        let height = if self.playlist_docked() {
            self.docked_height_cap()
        } else {
            self.compact_height().unwrap_or(0)
        };
        #[cfg(test)]
        self.test_resize_count.set(self.test_resize_count.get() + 1);
        self.sender.resize(width, height);
    }

    pub(crate) fn apply_deck_sized(&mut self, height: f32) -> bool {
        if !height.is_finite() || self.deck_height == Some(height) {
            return false;
        }
        let prev_compact = self.compact_height();
        self.deck_height = Some(height);
        let next_compact = self.compact_height();
        if self.playlist_docked() {
            if !self.window_constrained
                && let Some((_, win_h)) = self.window_size
                && ((prev_compact.is_none() && win_h < self.docked_height_cap() as f32)
                    || win_h < next_compact.unwrap_or(0) as f32)
            {
                self.fit_main_window();
            }
            return next_compact != prev_compact;
        }
        if self.window_size.is_some() && !self.window_constrained {
            self.fit_main_window();
        }
        true
    }

    pub(crate) fn apply_window_changed(&mut self, geometry: &WindowGeometry) -> bool {
        let suspended_changed = self.suspended != geometry.state.suspended;
        self.suspended = geometry.state.suspended;
        if suspended_changed
            || (!self.suspended && self.is_playing() && self.spectrum_timer.is_none())
        {
            self.update_spectrum_driver();
        }
        let constrained =
            geometry.state.maximized || geometry.state.fullscreen || geometry.state.tiled;
        let was_constrained = self.window_constrained;
        self.window_constrained = constrained;
        let mut changed = constrained != was_constrained;
        if !geometry.width.is_finite()
            || !geometry.height.is_finite()
            || geometry.width <= 0.0
            || geometry.height <= 0.0
        {
            return changed;
        }
        let first_geometry = self.window_size.is_none();
        self.window_size = Some((geometry.width, geometry.height));
        if constrained {
            return changed;
        }
        let off_docked_size = self.playlist_docked()
            && ((geometry.width - DEFAULT_WINDOW_SIZE.0 as f32).abs() > 0.5
                || (geometry.height - self.docked_height_cap() as f32).abs() > 0.5);
        if was_constrained || (first_geometry && off_docked_size) {
            self.fit_main_window();
            changed = true;
        }
        changed
    }
}

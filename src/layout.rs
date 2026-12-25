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

    /// Grows the main window to the remembered playlist height while the
    /// playlist is docked, else shrinks it to the height the deck takes.
    fn fit_main_window(&self) {
        let width = self.window_size.map_or(DEFAULT_WINDOW_SIZE.0, |(w, _)| {
            (w.round() as u32).max(MIN_WINDOW_WIDTH)
        });
        let compact = self.compact_height().unwrap_or(0);
        let height = if self.playlist_docked() {
            self.expanded_height
                .unwrap_or(DEFAULT_WINDOW_SIZE.1)
                .max(compact)
        } else {
            compact
        };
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
            if prev_compact.is_none()
                && !self.window_constrained
                && let Some(compact) = next_compact
                && let Some((_, win_h)) = self.window_size
                && win_h <= compact as f32
                && self.expanded_height.unwrap_or(DEFAULT_WINDOW_SIZE.1) > compact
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
        let sized_by_person = !constrained;
        // A frame still at the deck's height (or before the deck is measured)
        // is not the user's docked playlist height.
        let taller_than_deck = self
            .compact_height()
            .is_some_and(|compact| geometry.height > compact as f32);
        if self.playlist_docked() && sized_by_person && taller_than_deck {
            let next = Some(geometry.height.round() as u32);
            if self.expanded_height != next {
                self.expanded_height = next;
                self.persist_state();
            }
        } else if ((first_geometry || was_constrained)
            && self.playlist_docked()
            && sized_by_person
            && !taller_than_deck
            && self.expanded_height.unwrap_or(DEFAULT_WINDOW_SIZE.1)
                > self.compact_height().unwrap_or(0))
            || (!self.playlist_docked() && was_constrained && !constrained)
        {
            self.fit_main_window();
            changed = true;
        }
        changed
    }
}

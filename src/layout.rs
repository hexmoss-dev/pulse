//! Window lifecycle, sizing around docked or detached playlist modes,
//! standalone detached-playlist promotion, tray activation, and drag-hover state.

use std::{path::PathBuf, time::Duration};

use meridian_toolkit::{
    prelude::*,
    tray::{Tray, TrayEvent, TrayMenuItem, TraySpec, TrayStatus},
};

use crate::{
    DEFAULT_WINDOW_SIZE, ID, MIN_WINDOW_WIDTH, Message, PendingConfirm, Pulse, VOLUME_STEP,
    queue::{PersistedState, Queue},
    tr, view,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DropState {
    #[default]
    Idle,
    HoveringPlayer,
    HoveringPlaylist,
}

impl Pulse {
    pub(crate) fn main_window_shown(&self) -> bool {
        self.main_window_visible && !self.background_hidden && !self.quitting
    }

    pub(crate) fn playlist_docked(&self) -> bool {
        self.main_window_shown() && self.playlist_visible && !self.playlist_detached
    }

    pub(crate) fn playlist_window_open(&self) -> bool {
        self.playlist_visible && self.playlist_detached && !self.background_hidden && !self.quitting
    }

    pub(crate) fn playlist_standalone(&self) -> bool {
        self.playlist_window_open() && !self.main_window_visible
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

    pub(crate) fn show_toast(&self, text: impl Into<String>) {
        if self.playlist_standalone() {
            self.sender.toast_on(view::PLAYLIST_WINDOW, text);
        } else {
            self.sender.toast(text);
        }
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
        if !self.playlist_docked() {
            self.docked_scroll_request = None;
            self.docked_scroll_bounds = None;
        }
        if !self.playlist_window_open() {
            if self.drop_state == DropState::HoveringPlaylist {
                self.drop_state = DropState::Idle;
            }
            self.confirm_in_playlist_window = false;
            self.playlist_suspended = false;
            self.playlist_window_scrolled = false;
            self.detached_scroll_request = None;
            self.detached_scroll_bounds = None;
        }
        if self.main_window_shown()
            && self.playlist_docked() != was_docked
            && !self.window_constrained
        {
            self.fit_main_window();
        }
        self.persist_state();
        true
    }

    /// Closes the detached playlist window and reopens the fixed-size 360x720
    /// main mini player with the playlist docked.
    pub(crate) fn attach_playlist(&mut self) -> bool {
        let was_hidden = !self.main_window_visible || self.background_hidden;
        self.main_window_visible = true;
        self.background_hidden = false;
        self.drop_state = DropState::Idle;
        let changed = self.set_playlist_mode(true, false);
        if was_hidden {
            if !changed {
                self.fit_main_window();
            }
            self.update_spectrum_driver();
            self.sender.raise();
            return true;
        }
        changed
    }

    /// Toggles playlist visibility; from standalone mode, hides the playlist
    /// and reopens the compact mini player so the app never drops to zero
    /// windows unintentionally.
    pub(crate) fn toggle_playlist(&mut self) -> bool {
        if self.playlist_standalone() {
            self.main_window_visible = true;
            self.background_hidden = false;
            let _ = self.set_playlist_mode(false, self.playlist_detached);
            self.fit_main_window();
            self.update_spectrum_driver();
            self.sender.raise();
            return true;
        }
        self.set_playlist_mode(!self.playlist_visible, self.playlist_detached)
    }

    /// Toggles between docked and detached playlist, attaching back to the main
    /// mini player when currently in standalone playlist mode.
    pub(crate) fn toggle_playlist_detached(&mut self) -> bool {
        if self.playlist_detached {
            self.attach_playlist()
        } else {
            self.set_playlist_mode(true, true)
        }
    }

    /// Closes the main mini window: if the detached playlist window is open,
    /// hides the mini window and promotes the playlist window to standalone
    /// player mode; otherwise honors `keep-in-background` or quits.
    pub(crate) fn close_main_window(&mut self) -> bool {
        if self.playlist_window_open() {
            self.main_window_visible = false;
            self.window_size = None;
            self.window_constrained = false;
            if self.drop_state == DropState::HoveringPlayer {
                self.drop_state = DropState::Idle;
            }
            self.update_spectrum_driver();
            self.persist_state();
            return true;
        }
        self.close_last_window()
    }

    /// Closes the detached playlist window: docks back into the main window if
    /// it is open, or honors `keep-in-background` / quits when it is the last
    /// visible window.
    pub(crate) fn close_playlist_window(&mut self) -> bool {
        if self.main_window_visible {
            return self.set_playlist_mode(true, false);
        }
        self.close_last_window()
    }

    fn close_last_window(&mut self) -> bool {
        if self.config.keep_in_background {
            self.background_hidden = true;
            self.reorder.cancel();
            self.drop_state = DropState::Idle;
            self.preferences_open = false;
            self.global_shortcuts_state.still_declined = false;
            self.pending_confirm = None;
            self.park_spectrum_immediately();
            self.persist_state_sync();
            return true;
        }
        self.quit();
        false
    }

    /// Focuses the currently open window (preferring the standalone playlist
    /// window in playlist-only mode) or restores the hidden window after a
    /// `keep-in-background` close.
    pub(crate) fn activate(&mut self, token: Option<String>) -> bool {
        let restored = self.background_hidden;
        if restored {
            self.background_hidden = false;
            self.update_spectrum_driver();
        }
        if self.playlist_standalone() {
            match token {
                Some(tok) if !tok.is_empty() => {
                    self.sender.activate_window(view::PLAYLIST_WINDOW, tok);
                }
                _ => self.sender.raise_window(view::PLAYLIST_WINDOW),
            }
            return restored;
        }
        if !self.main_window_visible {
            self.main_window_visible = true;
            self.update_spectrum_driver();
            self.raise_main_with_token(token);
            return true;
        }
        self.raise_main_with_token(token);
        restored
    }

    fn raise_main_with_token(&self, token: Option<String>) {
        match token {
            Some(tok) if !tok.is_empty() => self.sender.activate(tok),
            _ => self.sender.raise(),
        }
    }

    fn tray_spec(&self) -> TraySpec {
        let play_label = if self.is_playing() {
            tr!("action-pause")
        } else {
            tr!("action-play")
        };
        TraySpec::new(ID, tr!("app-title"))
            .icon_name("org.hexmoss.Pulse-symbolic")
            .status(TrayStatus::Active)
            .menu([
                TrayMenuItem::item("show", tr!("app-title")),
                TrayMenuItem::separator(),
                TrayMenuItem::item("play-pause", play_label).enabled(!self.queue.is_empty()),
                TrayMenuItem::item("previous", tr!("action-previous"))
                    .enabled(self.can_step_previous()),
                TrayMenuItem::item("next", tr!("action-next")).enabled(self.queue.can_go_next()),
                TrayMenuItem::separator(),
                TrayMenuItem::item("quit", tr!("action-quit")),
            ])
    }

    pub(crate) fn update_tray(&self) {
        if let Some(tray) = &self.tray {
            tray.update(self.tray_spec());
        }
    }

    pub(crate) fn sync_tray(&mut self) {
        if !self.tray_enabled {
            return;
        }
        if !self.config.keep_in_background {
            self.tray = None;
            return;
        }
        let spec = self.tray_spec();
        if let Some(tray) = &self.tray {
            tray.update(spec);
        } else {
            self.tray = Some(Tray::new(spec));
        }
    }

    pub(crate) fn apply_tray_event(&mut self, event: TrayEvent) -> bool {
        match event {
            TrayEvent::Activate { activation_token }
            | TrayEvent::SecondaryActivate { activation_token } => self.activate(activation_token),
            TrayEvent::Scroll { delta, .. } => {
                let step = if delta > 0 { VOLUME_STEP } else { -VOLUME_STEP };
                self.set_volume(self.volume + step, true);
                true
            }
            TrayEvent::MenuItem {
                id,
                activation_token,
            } => match id.as_str() {
                "show" => self.activate(activation_token),
                "play-pause" => {
                    self.toggle_play_pause();
                    true
                }
                "previous" => {
                    self.go_previous();
                    true
                }
                "next" => {
                    self.go_next(false);
                    true
                }
                "quit" => {
                    self.quit();
                    false
                }
                _ => false,
            },
            _ => false,
        }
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

    pub(crate) fn apply_playlist_window_changed(&mut self, geometry: &WindowGeometry) -> bool {
        let suspended_changed = self.playlist_suspended != geometry.state.suspended;
        self.playlist_suspended = geometry.state.suspended;
        if suspended_changed
            || (!self.playlist_suspended
                && self.playlist_standalone()
                && self.is_playing()
                && self.spectrum_timer.is_none())
        {
            self.update_spectrum_driver();
        }
        false
    }

    pub(crate) fn apply_window_message(&mut self, message: Message) -> bool {
        match message {
            Message::TogglePlaylist => self.toggle_playlist(),
            Message::SetPlaylistVisible(visible) => {
                if !visible && self.playlist_standalone() {
                    self.toggle_playlist()
                } else {
                    self.set_playlist_mode(visible, self.playlist_detached)
                }
            }
            Message::TogglePlaylistDetached => self.toggle_playlist_detached(),
            Message::SetPlaylistDetached(detached) => {
                if detached {
                    self.set_playlist_mode(true, true)
                } else {
                    self.attach_playlist()
                }
            }
            Message::AttachPlaylist | Message::AttachDropped => self.attach_playlist(),
            Message::DetachCarried => {
                self.set_playlist_mode(true, true);
                self.sender.carry_window(view::PLAYLIST_WINDOW);
                true
            }
            Message::SetExpandedHeight(height) => {
                let next = (height > 0).then_some(height.min(DEFAULT_WINDOW_SIZE.1));
                if self.expanded_height == next {
                    return false;
                }
                self.expanded_height = next;
                self.persist_state();
                true
            }
            Message::DeckSized(height) => self.apply_deck_sized(height),
            Message::WindowChanged(geometry) => self.apply_window_changed(&geometry),
            Message::PlaylistWindowChanged(geometry) => {
                self.apply_playlist_window_changed(&geometry)
            }
            Message::DockedPlaylistScrollBounds(bounds) => {
                self.docked_scroll_bounds = Some(bounds);
                false
            }
            Message::PlaylistWindowScrollBounds(bounds) => {
                self.detached_scroll_bounds = Some(bounds);
                let next = bounds.offset > 0.5 && !self.queue.is_empty();
                if self.playlist_window_scrolled == next {
                    return false;
                }
                self.playlist_window_scrolled = next;
                true
            }
            Message::SetPreferencesOpen(open) => {
                let changed = self.preferences_open != open;
                self.preferences_open = open;
                if !open {
                    self.global_shortcuts_state.still_declined = false;
                }
                changed
            }
            Message::Activate(token) => self.activate(token),
            Message::Tray(event) => self.apply_tray_event(event),
            Message::CloseRequested => self.close_main_window(),
            Message::PlaylistCloseRequested => self.close_playlist_window(),
            Message::Quit => {
                self.quit();
                false
            }
            #[cfg(test)]
            other => {
                self.apply_test_placement_message(&other);
                false
            }
            #[cfg(not(test))]
            _ => false,
        }
    }

    #[cfg(test)]
    fn apply_test_placement_message(&mut self, message: &Message) {
        match message {
            Message::TestPlaced(name, placed) => {
                self.test_places.insert(name, *placed);
            }
            Message::TestRowPlaced(id, placed) => {
                self.test_row_places.borrow_mut().insert(*id, *placed);
            }
            Message::TestNumberPlaced(id, placed) => {
                self.test_number_places.borrow_mut().insert(*id, *placed);
            }
            Message::TestTitlePlaced(id, placed) => {
                self.test_title_places.borrow_mut().insert(*id, *placed);
            }
            _ => {}
        }
    }

    pub(crate) fn restore_persisted(&mut self, saved: Option<PersistedState>) {
        let Some(saved) = saved else {
            return;
        };
        self.volume = if saved.volume.is_finite() {
            saved.volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if self.volume > 0.001 {
            self.last_nonzero_volume = self.volume;
        }
        self.muted = saved.muted;
        self.playlist_visible = saved.playlist_visible;
        self.playlist_detached = saved.playlist_detached;
        self.expanded_height = saved
            .expanded_height
            .filter(|&height| height > 0)
            .map(|height| height.min(DEFAULT_WINDOW_SIZE.1));
        self.engine.set_volume(self.volume);
        self.engine.set_muted(self.muted);
        self.queue.restore_unchecked(&saved);
        if self.queue.is_empty() {
            return;
        }
        let ids: Vec<(u64, PathBuf)> = self
            .queue
            .items()
            .iter()
            .map(|item| (item.id, item.path.clone()))
            .collect();
        let priority_id = self.queue.current().map(|item| item.id);
        self.spawn_meta_batch(ids.clone(), priority_id);
        let generation = self.open_generation;
        self.sender
            .spawn_blocking(move || Message::PruneUnavailableRestored {
                generation,
                missing_ids: Queue::find_unavailable_ids(&ids),
            })
            .detach();
        let resume = Duration::from_millis(saved.position_ms);
        self.load_current_with_persist(resume, false, false);
    }

    fn persisted_snapshot(&self) -> PersistedState {
        let mut snapshot = self
            .queue
            .snapshot(self.current_position(), self.volume, self.muted);
        snapshot.playlist_visible = self.playlist_visible;
        snapshot.playlist_detached = self.playlist_detached;
        snapshot.expanded_height = self.expanded_height;
        snapshot
    }

    pub(crate) fn persist_state(&self) {
        self.state_saver.save(self.persisted_snapshot());
    }

    pub(crate) fn persist_state_sync(&self) {
        self.state_saver.save_sync(self.persisted_snapshot());
    }

    /// Saves the queue at once, then closes both windows and ends the program.
    pub(crate) fn quit(&mut self) {
        self.persist_state_sync();
        self.quitting = true;
        self.tray = None;
        self.sender.close();
        self.sender.quit();
    }
}

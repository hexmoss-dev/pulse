//! Queue editing, multi-item selection, drag-and-drop reordering, and in-memory undo.

use std::{collections::HashSet, path::PathBuf, time::Duration};

use meridian_toolkit::prelude::*;

use crate::{OpenOrigin, PendingConfirm, Pulse, UndoToastKind, mpris::PlaybackStatus, tr};

/// Caps in-memory queue history after repeated replace or clear operations.
const MAX_UNDO_HISTORY: usize = 32;

impl Pulse {
    pub(crate) fn add_collected(&mut self, paths: Vec<PathBuf>, replace: bool, origin: OpenOrigin) {
        self.undo_toast = None;
        if paths.is_empty() {
            self.show_toast(tr!("toast-no-audio-found"));
            return;
        }
        let interactive = origin != OpenOrigin::External;
        if replace && interactive && self.queue.len() > 1 {
            self.pending_confirm = Some(PendingConfirm::ReplaceQueue(paths));
            self.confirm_in_playlist_window = self.playlist_window_open()
                && (origin == OpenOrigin::PlaylistWindow || !self.main_window_shown());
            return;
        }
        self.apply_collected(paths, replace, !interactive);
    }

    pub(crate) fn apply_collected(
        &mut self,
        paths: Vec<PathBuf>,
        replace: bool,
        show_replaced_toast: bool,
    ) {
        self.pending_confirm = None;
        self.undo_toast = None;
        if paths.is_empty() {
            self.show_toast(tr!("toast-no-audio-found"));
            return;
        }
        let was_empty = self.queue.is_empty();
        let added = if replace {
            self.push_undo_snapshot();
            self.reorder.cancel();
            self.clear_selection_state();
            self.cancel_meta_reads();
            let added = self.queue.replace(paths, 0);
            self.retain_cached_for_queue();
            added
        } else {
            self.queue.append(paths)
        };
        let start = self.queue.len().saturating_sub(added.len());
        let to_read: Vec<(u64, PathBuf)> = self.queue.items()[start..]
            .iter()
            .map(|item| (item.id, item.path.clone()))
            .collect();
        let priority_id = self.queue.current().map(|item| item.id);
        self.spawn_meta_batch(to_read, priority_id);
        if replace || was_empty {
            self.load_current(Duration::ZERO, true);
        } else {
            self.sync_mpris();
            self.persist_state();
        }
        if replace && !was_empty && show_replaced_toast {
            self.show_undo_toast(UndoToastKind::Replaced);
        }
    }

    pub(crate) fn request_remove_selected_tracks(&mut self) -> bool {
        let mut seen = HashSet::new();
        let valid: Vec<u64> = self
            .selected_ids
            .iter()
            .copied()
            .filter(|id| self.queue.index_of(*id).is_some() && seen.insert(*id))
            .collect();
        if valid.is_empty() {
            return false;
        }
        if valid.len() == 1 {
            return self.remove_tracks(&valid);
        }
        self.pending_confirm = Some(PendingConfirm::RemoveTracks(valid));
        self.confirm_in_playlist_window = self.playlist_window_open();
        true
    }

    pub(crate) fn remove_tracks(&mut self, ids: &[u64]) -> bool {
        if ids.is_empty() {
            return false;
        }
        if !ids.iter().any(|id| self.queue.index_of(*id).is_some()) {
            return false;
        }
        self.push_undo_snapshot();
        let prev_len = self.queue.len();
        let was_playing = self.is_playing();
        let current_changed = self.queue.remove_ids(ids);
        if self.queue.len() == prev_len {
            self.undo_stack.pop_back();
            return false;
        }
        self.reorder.cancel();
        self.prune_selection();
        self.retain_cached_for_queue();
        if current_changed {
            self.load_current(Duration::ZERO, was_playing);
        } else {
            self.sync_mpris();
            self.persist_state();
        }
        true
    }

    pub(crate) fn prune_unavailable_restored(
        &mut self,
        generation: u64,
        missing_ids: &[u64],
    ) -> bool {
        if generation != self.open_generation || missing_ids.is_empty() {
            return false;
        }
        let prev_len = self.queue.len();
        let was_playing = self.is_playing();
        let current_changed = self.queue.remove_ids(missing_ids);
        if self.queue.len() == prev_len {
            return false;
        }
        self.reorder.cancel();
        self.prune_selection();
        self.retain_cached_for_queue();
        if current_changed {
            self.load_current(Duration::ZERO, was_playing);
        } else {
            self.sync_mpris();
            self.persist_state();
        }
        true
    }

    pub(crate) fn move_track_by(&mut self, id: u64, delta: isize) -> bool {
        let Some(pos) = self.queue.index_of(id) else {
            return false;
        };
        let Some(target) = pos.checked_add_signed(delta) else {
            return false;
        };
        if !self.queue.move_item(pos, target) {
            return false;
        }
        if self.selected_ids.len() > 1 {
            self.sort_selection_visual();
        }
        self.sync_mpris();
        self.persist_state();
        true
    }

    pub(crate) fn move_selected_tracks(&mut self, delta: isize) -> bool {
        if !self.queue.shift_ids_by(&self.selected_ids, delta) {
            return false;
        }
        self.sync_mpris();
        self.persist_state();
        true
    }

    pub(crate) fn apply_reorder(&mut self, event: &ReorderEvent<u64>) -> bool {
        let moved = if let Some(drop) =
            self.reorder
                .update_list_with_selection(event, self.queue.ids(), &self.selected_ids)
            && let ReorderTarget::Slot { index, .. } = drop.target
            && self.queue.move_ids_to(&drop.items, index)
        {
            if self.selected_ids.len() > 1 {
                self.sort_selection_visual();
            }
            self.sync_mpris();
            self.persist_state();
            true
        } else {
            false
        };
        self.reorder.needs_rebuild() || moved
    }

    pub(crate) fn request_clear_queue(&mut self) -> bool {
        if self.queue.is_empty() {
            return false;
        }
        self.pending_confirm = Some(PendingConfirm::ClearQueue);
        self.confirm_in_playlist_window = self.playlist_window_open();
        true
    }

    pub(crate) fn dismiss_confirm(&mut self) -> bool {
        self.confirm_in_playlist_window = false;
        self.pending_confirm.take().is_some()
    }

    pub(crate) fn confirm_pending(&mut self) -> bool {
        self.confirm_in_playlist_window = false;
        let Some(pending) = self.pending_confirm.take() else {
            return false;
        };
        match pending {
            PendingConfirm::ClearQueue => self.clear_queue(),
            PendingConfirm::RemoveTracks(ids) => self.remove_tracks(&ids),
            PendingConfirm::ReplaceQueue(paths) => {
                self.apply_collected(paths, true, false);
                true
            }
        }
    }

    pub(crate) fn clear_queue(&mut self) -> bool {
        if self.queue.is_empty() {
            return false;
        }
        self.pending_confirm = None;
        self.push_undo_snapshot();
        self.open_generation = self.open_generation.wrapping_add(1);
        self.reorder.cancel();
        self.clear_selection_state();
        self.cancel_meta_reads();
        self.queue.clear();
        self.playlist_window_scrolled = false;
        self.docked_scroll_request = None;
        self.detached_scroll_request = None;
        self.docked_scroll_bounds = None;
        self.detached_scroll_bounds = None;
        self.retain_cached_for_queue();
        self.stop_playback();
        self.show_undo_toast(UndoToastKind::Cleared);
        true
    }

    fn show_undo_toast(&mut self, kind: UndoToastKind) {
        self.undo_toast_gen = self.undo_toast_gen.wrapping_add(1);
        self.undo_toast = Some((self.undo_toast_gen, kind));
    }

    pub(crate) fn undo_queue(&mut self) -> bool {
        let Some(snapshot) = self.undo_stack.pop_back() else {
            return false;
        };
        self.pending_confirm = None;
        self.undo_toast = None;
        self.open_generation = self.open_generation.wrapping_add(1);
        self.reorder.cancel();
        self.clear_selection_state();
        self.cancel_meta_reads();

        let active_track = (self.status != PlaybackStatus::Stopped)
            .then(|| {
                self.queue
                    .current()
                    .map(|item| (item.id, item.path.clone()))
            })
            .flatten();
        let active_match = active_track
            .as_ref()
            .map(|(id, path)| (*id, path.as_path()));
        let preserved_active = self.queue.restore_undo(snapshot, active_match);
        self.retain_cached_for_queue();

        let priority_id = self.queue.current().map(|item| item.id);
        let missing_meta: Vec<(u64, PathBuf)> = self
            .queue
            .items()
            .iter()
            .filter(|item| {
                !self.covers.contains_key(&item.path)
                    || (priority_id == Some(item.id)
                        && self.covers.get(&item.path).is_some_and(|cover| {
                            !self.cover_blobs.contains_key(&cover.content_hash)
                        }))
            })
            .map(|item| (item.id, item.path.clone()))
            .collect();
        self.spawn_meta_batch(missing_meta, priority_id);

        if preserved_active {
            if let Some(track) = self.queue.current()
                && !self.waveforms.contains_key(&track.path)
            {
                self.ensure_waveform(track.path.clone());
            }
            self.sync_mpris();
            self.persist_state();
        } else {
            self.stop_playback();
            if let Some(track) = self.queue.current() {
                self.ensure_waveform(track.path.clone());
            }
        }
        true
    }

    fn push_undo_snapshot(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(self.queue.capture_undo());
    }

    pub(crate) fn set_selection(&mut self, ids: Vec<u64>) -> bool {
        let wanted: HashSet<u64> = ids.into_iter().collect();
        let next: Vec<u64> = if wanted.len() <= 1 {
            wanted
                .into_iter()
                .filter(|id| self.queue.index_of(*id).is_some())
                .collect()
        } else {
            let mut valid: Vec<u64> = wanted
                .into_iter()
                .filter(|id| self.queue.index_of(*id).is_some())
                .collect();
            valid.sort_unstable_by_key(|&id| self.queue.index_of(id).unwrap_or(usize::MAX));
            valid
        };
        let next_anchor = next.last().copied();
        if self.selected_ids == next && self.selection_anchor == next_anchor {
            return false;
        }
        if self.selected_ids != next {
            self.selected_set = next.iter().copied().collect();
            self.selected_ids = next;
            self.selection_rev = self.selection_rev.wrapping_add(1);
        }
        self.selection_anchor = next_anchor;
        true
    }

    pub(crate) fn toggle_track_selected(&mut self, id: u64) -> bool {
        let Some(target_idx) = self.queue.index_of(id) else {
            return false;
        };
        if self.selected_set.remove(&id) {
            if let Ok(pos) = self.selected_ids.binary_search_by_key(&target_idx, |&sid| {
                self.queue.index_of(sid).unwrap_or(usize::MAX)
            }) {
                self.selected_ids.remove(pos);
            } else if let Some(pos) = self.selected_ids.iter().position(|&sid| sid == id) {
                self.selected_ids.remove(pos);
            }
        } else {
            self.selected_set.insert(id);
            let insert_at = self
                .selected_ids
                .binary_search_by_key(&target_idx, |&sid| {
                    self.queue.index_of(sid).unwrap_or(usize::MAX)
                })
                .unwrap_or_else(|pos| pos);
            self.selected_ids.insert(insert_at, id);
        }
        self.selection_rev = self.selection_rev.wrapping_add(1);
        self.selection_anchor = Some(id);
        true
    }

    pub(crate) fn select_track_range(&mut self, target_id: u64) -> bool {
        let Some(target_idx) = self.queue.index_of(target_id) else {
            return false;
        };
        let anchor_id = self
            .selection_anchor
            .or_else(|| self.queue.current().map(|item| item.id));
        let anchor_idx = anchor_id
            .and_then(|aid| self.queue.index_of(aid))
            .unwrap_or(target_idx);
        let (start, end) = if anchor_idx <= target_idx {
            (anchor_idx, target_idx)
        } else {
            (target_idx, anchor_idx)
        };
        let next = self.queue.ids()[start..=end].to_vec();
        if self.selected_ids != next {
            self.selected_set = next.iter().copied().collect();
            self.selected_ids = next;
            self.selection_rev = self.selection_rev.wrapping_add(1);
        }
        if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.queue.items()[anchor_idx].id);
        }
        true
    }

    pub(crate) fn select_all_tracks(&mut self) -> bool {
        let all = self.queue.ids();
        if self.selected_ids == all {
            return false;
        }
        self.selection_anchor = self
            .selection_anchor
            .filter(|id| self.queue.index_of(*id).is_some())
            .or_else(|| all.first().copied());
        self.selected_ids = all.to_vec();
        self.selected_set = all.iter().copied().collect();
        self.selection_rev = self.selection_rev.wrapping_add(1);
        true
    }

    pub(crate) fn clear_selection(&mut self) -> bool {
        if self.selected_ids.is_empty() && self.selection_anchor.is_none() && !self.selecting {
            return false;
        }
        self.clear_selection_state();
        true
    }

    /// Enters or leaves choosing rows, where presses choose rows instead of
    /// playing them; leaving lets go of what was chosen.
    pub(crate) fn set_selecting(&mut self, selecting: bool) -> bool {
        let selecting = selecting && !self.queue.is_empty();
        if self.selecting == selecting {
            return false;
        }
        self.selecting = selecting;
        self.selection_rev = self.selection_rev.wrapping_add(1);
        if !selecting {
            self.reorder.cancel();
            self.clear_selection_state();
        }
        true
    }

    /// Selects the row `delta` rows from the focused one (the selection's
    /// anchor, else the current track) and scrolls it into sight.
    pub(crate) fn select_adjacent(&mut self, delta: isize) -> bool {
        let items = self.queue.items();
        let Some(last) = items.len().checked_sub(1) else {
            return false;
        };
        let focused = self
            .selection_anchor
            .or_else(|| self.queue.current().map(|item| item.id))
            .and_then(|id| self.queue.index_of(id));
        let target = focused.map_or(if delta < 0 { last } else { 0 }, |at| {
            at.saturating_add_signed(delta).min(last)
        });
        let id = items[target].id;
        self.sender.reveal(crate::ui::track_row_key(id));
        self.set_selection(vec![id])
    }

    /// Plays the focused row, the selection's anchor.
    pub(crate) fn play_selected(&mut self) -> bool {
        let Some(id) = self.selection_anchor else {
            return false;
        };
        if !self.queue.select_id(id) {
            return false;
        }
        self.load_current(Duration::ZERO, true);
        true
    }

    /// Requests a smooth scroll to the active track in whichever playlist view
    /// is currently open.
    pub(crate) fn scroll_to_current_track(&mut self) -> bool {
        if self.queue.current_index().is_none() {
            return false;
        }
        if self.playlist_window_open() {
            self.scroll_request_seq = self.scroll_request_seq.wrapping_add(1);
            self.detached_scroll_request = Some(self.scroll_request_seq);
            return true;
        }
        if self.playlist_docked() {
            self.scroll_request_seq = self.scroll_request_seq.wrapping_add(1);
            self.docked_scroll_request = Some(self.scroll_request_seq);
            return true;
        }
        false
    }

    pub(crate) fn clear_selection_state(&mut self) {
        if !self.selected_ids.is_empty() || self.selecting {
            self.selected_ids.clear();
            self.selected_set.clear();
            self.selecting = false;
            self.selection_rev = self.selection_rev.wrapping_add(1);
        }
        self.selection_anchor = None;
    }

    fn prune_selection(&mut self) {
        let prev_len = self.selected_ids.len();
        self.selected_ids
            .retain(|id| self.queue.index_of(*id).is_some());
        let selection_changed = self.selected_ids.len() != prev_len;
        if selection_changed {
            self.selected_set = self.selected_ids.iter().copied().collect();
        }
        if let Some(anchor) = self.selection_anchor
            && self.queue.index_of(anchor).is_none()
        {
            self.selection_anchor = self.selected_ids.last().copied();
        }
        let selecting_changed = self.queue.is_empty() && self.selecting;
        if selecting_changed {
            self.selecting = false;
        }
        if selection_changed || selecting_changed {
            self.selection_rev = self.selection_rev.wrapping_add(1);
        }
    }

    fn sort_selection_visual(&mut self) {
        self.selected_ids
            .sort_unstable_by_key(|&id| self.queue.index_of(id).unwrap_or(usize::MAX));
    }
}

//! Playback queue state, shuffle/repeat navigation, multi-item reordering,
//! in-memory undo snapshots, and XDG state persistence.

mod persistence;

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

#[cfg(test)]
pub use self::persistence::save_state;
pub use self::persistence::{PersistedState, StateSaver, load_state};
use crate::library::fallback_title;

/// Repeat behavior when advancing through the queue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepeatMode {
    #[default]
    Off,
    Queue,
    One,
}

impl RepeatMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::Queue,
            Self::Queue => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn as_mpris(self) -> &'static str {
        match self {
            Self::Off => "None",
            Self::Queue => "Playlist",
            Self::One => "Track",
        }
    }

    pub fn from_mpris(status: &str) -> Option<Self> {
        match status {
            "None" => Some(Self::Off),
            "Playlist" => Some(Self::Queue),
            "Track" => Some(Self::One),
            _ => None,
        }
    }
}

/// One queued track with stable identifier and display metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueItem {
    pub id: u64,
    pub path: PathBuf,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: Option<Duration>,
}

/// Purely in-memory queue snapshot captured before destructive queue replacements or clears.
#[derive(Debug, Clone)]
pub struct QueueSnapshot {
    items: Vec<QueueItem>,
    current: Option<usize>,
    shuffle_order: Vec<usize>,
}

/// Ordered audio playback queue with optional shuffle permutation and repeat mode.
#[derive(Debug, Clone, Default)]
pub struct Queue {
    items: Vec<QueueItem>,
    current: Option<usize>,
    shuffle: bool,
    shuffle_order: Vec<usize>,
    repeat: RepeatMode,
    next_id: u64,
}

impl Queue {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            ..Self::default()
        }
    }

    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[cfg(test)]
    pub fn current_index(&self) -> Option<usize> {
        self.current
    }

    pub fn current(&self) -> Option<&QueueItem> {
        self.current.and_then(|idx| self.items.get(idx))
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    #[cfg(test)]
    pub fn shuffle_order(&self) -> &[usize] {
        &self.shuffle_order
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    /// Appends `paths` to the queue, selecting the first appended item if the queue was empty.
    /// Returns the IDs of newly added items.
    pub fn append(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> Vec<u64> {
        let was_empty = self.items.is_empty();
        let start_idx = self.items.len();
        let mut added = Vec::new();
        for path in paths {
            let id = self.alloc_id();
            let title = fallback_title(&path);
            self.items.push(QueueItem {
                id,
                path,
                title,
                artist: None,
                album: None,
                duration: None,
            });
            added.push(id);
        }
        if added.is_empty() {
            return added;
        }
        if was_empty {
            self.current = Some(0);
        }
        if self.shuffle {
            let new_indices: Vec<usize> = (start_idx..self.items.len()).collect();
            self.shuffle_order.extend(new_indices);
        }
        added
    }

    /// Replaces the entire queue with `paths`, selecting `start_index` if non-empty.
    pub fn replace(&mut self, paths: Vec<PathBuf>, start_index: usize) -> Vec<u64> {
        self.items.clear();
        self.shuffle_order.clear();
        self.current = None;
        let added = self.append(paths);
        if !self.items.is_empty() {
            self.current = Some(start_index.min(self.items.len() - 1));
            if self.shuffle {
                self.rebuild_shuffle(default_seed());
            }
        }
        added
    }

    /// Updates tags/duration for the queued item matching `id`.
    pub fn update_meta(
        &mut self,
        id: u64,
        title: String,
        artist: Option<String>,
        album: Option<String>,
        duration: Option<Duration>,
    ) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.title = title;
            item.artist = artist;
            item.album = album;
            if duration.is_some() {
                item.duration = duration;
            }
        }
    }

    /// Updates duration for the queued item matching `path` when discovered by decoding.
    pub fn update_duration_for_path(&mut self, path: &Path, duration: Duration) {
        for item in &mut self.items {
            if item.path == path {
                item.duration = Some(duration);
            }
        }
    }

    /// Selects the track with `id`, returning true if found.
    pub fn select_id(&mut self, id: u64) -> bool {
        let Some(idx) = self.items.iter().position(|item| item.id == id) else {
            return false;
        };
        self.current = Some(idx);
        true
    }

    /// Removes the item with `id`. Returns `true` if the currently active track changed.
    #[cfg(test)]
    pub fn remove_id(&mut self, id: u64) -> bool {
        self.remove_ids(&[id])
    }

    /// Removes all items whose IDs appear in `ids` while preserving `current` and
    /// `shuffle_order`. Returns `true` if the currently active track was removed.
    pub fn remove_ids(&mut self, ids: &[u64]) -> bool {
        if ids.is_empty() || self.items.is_empty() {
            return false;
        }
        let remove_set: HashSet<u64> = ids.iter().copied().collect();
        let old_len = self.items.len();
        let mut old_to_new: Vec<Option<usize>> = vec![None; old_len];
        let mut kept = Vec::with_capacity(old_len);
        for (old_idx, item) in self.items.drain(..).enumerate() {
            if !remove_set.contains(&item.id) {
                old_to_new[old_idx] = Some(kept.len());
                kept.push(item);
            }
        }
        if kept.len() == old_len {
            self.items = kept;
            return false;
        }
        let next_shuffled = self.next_surviving_shuffled(&old_to_new);
        self.items = kept;
        self.shuffle_order = self
            .shuffle_order
            .iter()
            .filter_map(|&old_idx| old_to_new[old_idx])
            .collect();
        self.remap_current_after_remove(&old_to_new, next_shuffled)
    }

    /// Moves an item from `from` to `to` while preserving `current` and `shuffle_order`.
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return false;
        }
        let mut order: Vec<usize> = (0..self.items.len()).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        self.apply_permutation(&order);
        true
    }

    /// Moves all items matching `ids` (preserving their current visual order) as a
    /// contiguous block inserted at `target_index` among the remaining items, while
    /// remapping `current` and `shuffle_order`.
    pub fn move_ids_to(&mut self, ids: &[u64], target_index: usize) -> bool {
        if ids.is_empty() || self.items.len() < 2 {
            return false;
        }
        let move_set: HashSet<u64> = ids.iter().copied().collect();
        let mut moved = Vec::new();
        let mut remaining = Vec::new();
        for (old_idx, item) in self.items.iter().enumerate() {
            if move_set.contains(&item.id) {
                moved.push(old_idx);
            } else {
                remaining.push(old_idx);
            }
        }
        if moved.is_empty() {
            return false;
        }
        let insert_at = target_index.min(remaining.len());
        let mut order = Vec::with_capacity(self.items.len());
        order.extend_from_slice(&remaining[..insert_at]);
        order.extend_from_slice(&moved);
        order.extend_from_slice(&remaining[insert_at..]);
        if order
            .iter()
            .enumerate()
            .all(|(new_idx, &old_idx)| new_idx == old_idx)
        {
            return false;
        }
        self.apply_permutation(&order);
        true
    }

    /// Shifts all items matching `ids` up (`delta < 0`) or down (`delta > 0`) by
    /// `|delta|` slots without reordering selected items relative to each other,
    /// preserving `current` and `shuffle_order`.
    pub fn shift_ids_by(&mut self, ids: &[u64], delta: isize) -> bool {
        if ids.is_empty() || delta == 0 || self.items.len() < 2 {
            return false;
        }
        let selected: HashSet<u64> = ids.iter().copied().collect();
        let mut order: Vec<usize> = (0..self.items.len()).collect();
        let mut marks: Vec<bool> = self
            .items
            .iter()
            .map(|item| selected.contains(&item.id))
            .collect();
        let steps = delta.unsigned_abs().min(self.items.len());
        let mut moved_any = false;
        for _ in 0..steps {
            let step_moved = if delta < 0 {
                shift_marked_up(&mut order, &mut marks)
            } else {
                shift_marked_down(&mut order, &mut marks)
            };
            if !step_moved {
                break;
            }
            moved_any = true;
        }
        if !moved_any {
            return false;
        }
        self.apply_permutation(&order);
        true
    }

    /// Captures an in-memory snapshot for undo before a destructive replace or clear.
    pub fn capture_undo(&self) -> QueueSnapshot {
        QueueSnapshot {
            items: self.items.clone(),
            current: self.current,
            shuffle_order: self.shuffle_order.clone(),
        }
    }

    /// Restores an in-memory queue snapshot.
    ///
    /// When `active_match` is provided (`(id, path)` of the currently playing or
    /// paused track) and that track exists in the restored queue (preferring exact
    /// ID match, then path match), `current` maps to that track and this returns
    /// `true` so playback can continue uninterrupted. Otherwise `current` restores
    /// the snapshot's active index marker and this returns `false`.
    pub fn restore_undo(
        &mut self,
        snapshot: QueueSnapshot,
        active_match: Option<(u64, &Path)>,
    ) -> bool {
        self.items = snapshot.items;
        let max_id = self.items.iter().map(|item| item.id).max().unwrap_or(0);
        if self.next_id <= max_id {
            self.next_id = max_id + 1;
        }

        let matched_idx = active_match.and_then(|(active_id, active_path)| {
            self.items
                .iter()
                .position(|item| item.id == active_id)
                .or_else(|| self.items.iter().position(|item| item.path == active_path))
        });

        let preserved_active = matched_idx.is_some();
        self.current = if let Some(idx) = matched_idx {
            Some(idx)
        } else if self.items.is_empty() {
            None
        } else {
            snapshot.current.map(|idx| idx.min(self.items.len() - 1))
        };

        if self.shuffle {
            if is_valid_permutation(&snapshot.shuffle_order, self.items.len()) {
                self.shuffle_order = snapshot.shuffle_order;
            } else {
                self.rebuild_shuffle(default_seed());
            }
        } else {
            self.shuffle_order.clear();
        }
        preserved_active
    }

    /// Clears all items from the queue.
    pub fn clear(&mut self) {
        self.items.clear();
        self.shuffle_order.clear();
        self.current = None;
    }

    pub fn set_shuffle(&mut self, enabled: bool) {
        self.set_shuffle_with_seed(enabled, default_seed());
    }

    pub fn set_shuffle_with_seed(&mut self, enabled: bool, seed: u64) {
        if self.shuffle == enabled {
            return;
        }
        self.shuffle = enabled;
        if enabled {
            self.rebuild_shuffle(seed);
        } else {
            self.shuffle_order.clear();
        }
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    pub fn cycle_repeat(&mut self) -> RepeatMode {
        self.repeat = self.repeat.cycle();
        self.repeat
    }

    /// Whether advancing to a next track is possible.
    pub fn can_go_next(&self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        if self.repeat == RepeatMode::Queue {
            return true;
        }
        self.order_position()
            .is_some_and(|pos| pos + 1 < self.order_len())
    }

    /// Whether stepping to a previous track is possible.
    pub fn can_go_previous(&self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        if self.repeat == RepeatMode::Queue {
            return true;
        }
        self.order_position().is_some_and(|pos| pos > 0)
    }

    /// Advances to the next track. When `auto_advance` is true and `RepeatMode::One`
    /// is active, returns the current index so playback restarts the same track.
    pub fn advance_next(&mut self, auto_advance: bool) -> Option<usize> {
        if self.items.is_empty() {
            return None;
        }
        if auto_advance && self.repeat == RepeatMode::One {
            return self.current;
        }
        let pos = self.order_position().unwrap_or(0);
        let len = self.order_len();
        let next_pos = if pos + 1 < len {
            pos + 1
        } else if self.repeat == RepeatMode::Queue {
            0
        } else {
            return None;
        };
        let next_idx = self.index_at_order(next_pos)?;
        self.current = Some(next_idx);
        Some(next_idx)
    }

    /// Moves to the previous track in playback order.
    pub fn step_previous(&mut self) -> Option<usize> {
        if self.items.is_empty() {
            return None;
        }
        let pos = self.order_position().unwrap_or(0);
        let len = self.order_len();
        let prev_pos = if pos > 0 {
            pos - 1
        } else if self.repeat == RepeatMode::Queue {
            len.saturating_sub(1)
        } else {
            return None;
        };
        let prev_idx = self.index_at_order(prev_pos)?;
        self.current = Some(prev_idx);
        Some(prev_idx)
    }

    /// Snapshots queue and audio state for persistence.
    pub fn snapshot(&self, position: Duration, volume: f32, muted: bool) -> PersistedState {
        PersistedState {
            paths: self.items.iter().map(|item| item.path.clone()).collect(),
            current: self.current,
            position_ms: u64::try_from(position.as_millis()).unwrap_or(u64::MAX),
            shuffle: self.shuffle,
            repeat: self.repeat,
            volume: volume.clamp(0.0, 1.0),
            muted,
            ..PersistedState::default()
        }
    }

    /// Restores queue state from persisted data, warning and skipping missing or
    /// unreadable files while remapping `current` onto the surviving entries.
    pub fn restore(&mut self, state: &PersistedState) {
        self.clear();
        let mut kept_paths = Vec::new();
        let mut mapped_current = None;
        for (idx, path) in state.paths.iter().enumerate() {
            match check_readable_file(path) {
                Ok(()) => {
                    if mapped_current.is_none() && state.current.is_some_and(|cur| idx >= cur) {
                        mapped_current = Some(kept_paths.len());
                    }
                    kept_paths.push(path.clone());
                }
                Err(reason) => {
                    tracing::warn!(
                        "skipping unavailable queued track {}: {reason}",
                        path.display()
                    );
                }
            }
        }
        self.append(kept_paths);
        if !self.items.is_empty() {
            let fallback = self.items.len() - 1;
            self.current = Some(match state.current {
                Some(_) => mapped_current.unwrap_or(fallback),
                None => 0,
            });
        }
        self.repeat = state.repeat;
        self.set_shuffle(state.shuffle);
    }

    fn apply_permutation(&mut self, order: &[usize]) {
        let mut slots: Vec<Option<QueueItem>> = self.items.drain(..).map(Some).collect();
        let mut remap = vec![0_usize; order.len()];
        self.items.reserve(order.len());
        for (new_idx, &old_idx) in order.iter().enumerate() {
            remap[old_idx] = new_idx;
            if let Some(item) = slots[old_idx].take() {
                self.items.push(item);
            }
        }
        if let Some(cur) = self.current {
            self.current = Some(remap[cur]);
        }
        for idx in &mut self.shuffle_order {
            *idx = remap[*idx];
        }
    }

    fn next_surviving_shuffled(&self, old_to_new: &[Option<usize>]) -> Option<usize> {
        if !self.shuffle {
            return None;
        }
        let cur = self.current?;
        if old_to_new[cur].is_some() {
            return None;
        }
        let order_pos = self.shuffle_order.iter().position(|&idx| idx == cur)?;
        self.shuffle_order[order_pos + 1..]
            .iter()
            .find_map(|&old_idx| old_to_new[old_idx])
    }

    fn remap_current_after_remove(
        &mut self,
        old_to_new: &[Option<usize>],
        next_shuffled: Option<usize>,
    ) -> bool {
        let Some(cur) = self.current else {
            return false;
        };
        if let Some(mapped) = old_to_new[cur] {
            self.current = Some(mapped);
            return false;
        }
        if self.items.is_empty() {
            self.current = None;
            return true;
        }
        self.current = if self.shuffle {
            next_shuffled
                .or_else(|| self.shuffle_order.last().copied())
                .or(Some(0))
        } else {
            old_to_new[cur + 1..]
                .iter()
                .find_map(|slot| *slot)
                .or_else(|| Some(self.items.len() - 1))
        };
        true
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn order_len(&self) -> usize {
        if self.shuffle {
            self.shuffle_order.len()
        } else {
            self.items.len()
        }
    }

    fn order_position(&self) -> Option<usize> {
        let cur = self.current?;
        if self.shuffle {
            self.shuffle_order.iter().position(|&idx| idx == cur)
        } else {
            Some(cur)
        }
    }

    fn index_at_order(&self, pos: usize) -> Option<usize> {
        if self.shuffle {
            self.shuffle_order.get(pos).copied()
        } else {
            (pos < self.items.len()).then_some(pos)
        }
    }

    fn rebuild_shuffle(&mut self, mut seed: u64) {
        let mut indices: Vec<usize> = (0..self.items.len()).collect();
        // Keep the currently playing track at the start of the shuffled order.
        if let Some(cur) = self.current
            && cur < indices.len()
        {
            indices.swap(0, cur);
            fisher_yates(&mut indices[1..], &mut seed);
        } else {
            fisher_yates(&mut indices, &mut seed);
        }
        self.shuffle_order = indices;
    }
}

fn shift_marked_up(order: &mut [usize], marks: &mut [bool]) -> bool {
    let mut moved = false;
    for idx in 1..order.len() {
        if marks[idx] && !marks[idx - 1] {
            order.swap(idx, idx - 1);
            marks.swap(idx, idx - 1);
            moved = true;
        }
    }
    moved
}

fn shift_marked_down(order: &mut [usize], marks: &mut [bool]) -> bool {
    let mut moved = false;
    for idx in (0..order.len().saturating_sub(1)).rev() {
        if marks[idx] && !marks[idx + 1] {
            order.swap(idx, idx + 1);
            marks.swap(idx, idx + 1);
            moved = true;
        }
    }
    moved
}

fn is_valid_permutation(order: &[usize], len: usize) -> bool {
    if order.len() != len {
        return false;
    }
    let mut seen = vec![false; len];
    for &idx in order {
        if idx >= len || seen[idx] {
            return false;
        }
        seen[idx] = true;
    }
    true
}

fn check_readable_file(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|err| err.to_string())?;
    if !meta.is_file() {
        return Err("not a regular file".to_owned());
    }
    fs::File::open(path).map_err(|err| err.to_string())?;
    Ok(())
}

fn fisher_yates(slice: &mut [usize], state: &mut u64) {
    if slice.len() < 2 {
        return;
    }
    if *state == 0 {
        *state = 0x9e37_79b9_7f4a_7c15;
    }
    for i in (1..slice.len()).rev() {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        let j = (*state as usize) % (i + 1);
        slice.swap(i, j);
    }
}

fn default_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |dur| dur.as_nanos() as u64)
}

#[cfg(test)]
mod tests;

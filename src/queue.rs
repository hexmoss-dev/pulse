//! Playback queue state, shuffle/repeat navigation, multi-item reordering,
//! in-memory undo snapshots, and XDG state persistence.

pub(crate) mod persistence;

use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    rc::Rc,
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
    items: Vec<Rc<QueueItem>>,
    current: Option<usize>,
    shuffle_order: Vec<usize>,
}

/// Ordered audio playback queue with optional shuffle permutation and repeat mode.
#[derive(Debug, Clone, Default)]
pub struct Queue {
    items: Vec<Rc<QueueItem>>,
    ids: Vec<u64>,
    id_index: HashMap<u64, usize>,
    current: Option<usize>,
    shuffle: bool,
    shuffle_order: Vec<usize>,
    repeat: RepeatMode,
    next_id: u64,
    revision: u64,
}

impl Queue {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            ..Self::default()
        }
    }

    pub fn items(&self) -> &[Rc<QueueItem>] {
        &self.items
    }

    pub fn ids(&self) -> &[u64] {
        &self.ids
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.id_index.get(&id).copied()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current
    }

    pub fn current(&self) -> Option<&QueueItem> {
        self.current
            .and_then(|idx| self.items.get(idx))
            .map(Rc::as_ref)
    }

    pub fn current_rc(&self) -> Option<Rc<QueueItem>> {
        self.current
            .and_then(|idx| self.items.get(idx))
            .map(Rc::clone)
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
        let iter = paths.into_iter();
        let extra = iter.size_hint().0;
        self.items.reserve(extra);
        self.ids.reserve(extra);
        self.id_index.reserve(extra);
        let mut added = Vec::with_capacity(extra);
        for path in iter {
            let id = self.alloc_id();
            let idx = self.items.len();
            let title = fallback_title(&path);
            self.items.push(Rc::new(QueueItem {
                id,
                path,
                title,
                artist: None,
                album: None,
                duration: None,
            }));
            self.ids.push(id);
            self.id_index.insert(id, idx);
            added.push(id);
        }
        if added.is_empty() {
            return added;
        }
        if was_empty {
            self.current = Some(0);
        }
        if self.shuffle {
            self.shuffle_order.extend(start_idx..self.items.len());
        }
        self.bump_revision();
        added
    }

    /// Replaces the entire queue with `paths`, selecting `start_index` if non-empty.
    pub fn replace(&mut self, paths: Vec<PathBuf>, start_index: usize) -> Vec<u64> {
        let had_items = !self.items.is_empty();
        self.items.clear();
        self.ids.clear();
        self.id_index.clear();
        self.shuffle_order.clear();
        self.current = None;
        let added = self.append(paths);
        if !self.items.is_empty() {
            self.current = Some(start_index.min(self.items.len() - 1));
            if self.shuffle {
                self.rebuild_shuffle(default_seed());
            }
        } else if had_items {
            self.bump_revision();
        }
        added
    }

    /// Updates tags/duration for the queued item matching `id`.
    /// Returns `true` if any visible metadata field changed.
    pub fn update_meta(
        &mut self,
        id: u64,
        title: String,
        artist: Option<String>,
        album: Option<String>,
        duration: Option<Duration>,
    ) -> bool {
        let Some(&idx) = self.id_index.get(&id) else {
            return false;
        };
        let item = &self.items[idx];
        let duration_changed = duration.is_some() && item.duration != duration;
        if item.title == title && item.artist == artist && item.album == album && !duration_changed
        {
            return false;
        }
        let item = Rc::make_mut(&mut self.items[idx]);
        item.title = title;
        item.artist = artist;
        item.album = album;
        if duration.is_some() {
            item.duration = duration;
        }
        self.bump_revision();
        true
    }

    /// Updates duration for the queued item matching `path` when discovered by decoding.
    pub fn update_duration_for_path(&mut self, path: &Path, duration: Duration) {
        let mut changed = false;
        for item in &mut self.items {
            if item.path == path && item.duration != Some(duration) {
                Rc::make_mut(item).duration = Some(duration);
                changed = true;
            }
        }
        if changed {
            self.bump_revision();
        }
    }

    /// Selects the track with `id`, returning true if found.
    pub fn select_id(&mut self, id: u64) -> bool {
        let Some(&idx) = self.id_index.get(&id) else {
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
        self.rebuild_indices();
        self.shuffle_order = self
            .shuffle_order
            .iter()
            .filter_map(|&old_idx| old_to_new[old_idx])
            .collect();
        let current_changed = self.remap_current_after_remove(&old_to_new, next_shuffled);
        self.bump_revision();
        current_changed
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
        let mut moved = Vec::with_capacity(move_set.len().min(self.items.len()));
        let mut remaining = Vec::with_capacity(self.items.len());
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
        let len = self.items.len();
        if ids.is_empty() || delta == 0 || len < 2 {
            return false;
        }
        let selected: HashSet<u64> = ids.iter().copied().collect();
        let mut selected_indices = Vec::with_capacity(selected.len().min(len));
        let mut unselected_indices = Vec::with_capacity(len);
        for (idx, item) in self.items.iter().enumerate() {
            if selected.contains(&item.id) {
                selected_indices.push(idx);
            } else {
                unselected_indices.push(idx);
            }
        }
        let count = selected_indices.len();
        if count == 0 || count == len {
            return false;
        }
        let steps = delta.unsigned_abs();
        let mut order = vec![usize::MAX; len];
        let mut moved_any = false;
        for (pos, &old_idx) in selected_indices.iter().enumerate() {
            let dest = if delta < 0 {
                let unmarked_before = old_idx - pos;
                old_idx - steps.min(unmarked_before)
            } else {
                let unmarked_after = (len - 1 - old_idx) - (count - 1 - pos);
                old_idx + steps.min(unmarked_after)
            };
            moved_any |= dest != old_idx;
            order[dest] = old_idx;
        }
        if !moved_any {
            return false;
        }
        let mut unselected = unselected_indices.into_iter();
        for slot in &mut order {
            if *slot == usize::MAX {
                *slot = unselected
                    .next()
                    .expect("unselected count equals unassigned order slots");
            }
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
        self.rebuild_indices();
        let max_id = self.ids.iter().copied().max().unwrap_or(0);
        if self.next_id <= max_id {
            self.next_id = max_id + 1;
        }

        let matched_idx = active_match.and_then(|(active_id, active_path)| {
            self.index_of(active_id)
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
        self.bump_revision();
        preserved_active
    }

    /// Clears all items from the queue.
    pub fn clear(&mut self) {
        if self.items.is_empty() && self.current.is_none() {
            return;
        }
        self.items.clear();
        self.ids.clear();
        self.id_index.clear();
        self.shuffle_order.clear();
        self.current = None;
        self.bump_revision();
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
        if self.items.len() <= 1 {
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
        if self.items.len() <= 1 {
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
        if !auto_advance && self.items.len() <= 1 {
            return None;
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
        if self.items.len() <= 1 {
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

    /// Restores queue state from persisted data in memory without touching the
    /// filesystem; callers prune missing entries asynchronously via
    /// [`Self::find_unavailable_ids`].
    pub fn restore_unchecked(&mut self, state: &PersistedState) {
        self.clear();
        self.append(state.paths.iter().cloned());
        if !self.items.is_empty() {
            let last = self.items.len() - 1;
            self.current = Some(state.current.map_or(0, |cur| cur.min(last)));
        }
        self.repeat = state.repeat;
        self.set_shuffle(state.shuffle);
    }

    /// Returns the IDs of queued items whose paths are missing or unreadable,
    /// warning once per unavailable file. Intended to run off the UI thread.
    pub fn find_unavailable_ids(items: &[(u64, PathBuf)]) -> Vec<u64> {
        let mut missing = Vec::new();
        for (id, path) in items {
            if let Err(reason) = check_readable_file(path) {
                tracing::warn!(
                    "skipping unavailable queued track {}: {reason}",
                    path.display()
                );
                missing.push(*id);
            }
        }
        missing
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    fn rebuild_indices(&mut self) {
        self.ids.clear();
        self.ids.reserve(self.items.len());
        self.id_index.clear();
        self.id_index.reserve(self.items.len());
        for (idx, item) in self.items.iter().enumerate() {
            self.ids.push(item.id);
            self.id_index.insert(item.id, idx);
        }
    }

    fn apply_permutation(&mut self, order: &[usize]) {
        let mut slots: Vec<Option<Rc<QueueItem>>> = self.items.drain(..).map(Some).collect();
        let mut remap = vec![0_usize; order.len()];
        self.items.reserve(order.len());
        self.ids.clear();
        self.ids.reserve(order.len());
        for (new_idx, &old_idx) in order.iter().enumerate() {
            remap[old_idx] = new_idx;
            if let Some(item) = slots[old_idx].take() {
                self.ids.push(item.id);
                self.items.push(item);
            }
        }
        for idx in self.id_index.values_mut() {
            *idx = remap[*idx];
        }
        if let Some(cur) = self.current {
            self.current = Some(remap[cur]);
        }
        for idx in &mut self.shuffle_order {
            *idx = remap[*idx];
        }
        self.bump_revision();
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

#[derive(Debug, thiserror::Error)]
enum TrackFileError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("not a regular file")]
    NotRegularFile,
}

fn check_readable_file(path: &Path) -> Result<(), TrackFileError> {
    match crate::library::open_regular_file(path) {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::InvalidInput => {
            Err(TrackFileError::NotRegularFile)
        }
        Err(err) => Err(TrackFileError::Io(err)),
    }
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

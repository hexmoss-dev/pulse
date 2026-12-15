//! Playback queue state, shuffle/repeat navigation, reordering, and XDG state persistence.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use meridian_files::{WriteOptions, write_whole};
use serde::{Deserialize, Serialize};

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

/// Serializable state persisted across restarts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersistedState {
    pub paths: Vec<PathBuf>,
    pub current: Option<usize>,
    pub position_ms: u64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub volume: f32,
    pub muted: bool,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            paths: Vec::new(),
            current: None,
            position_ms: 0,
            shuffle: false,
            repeat: RepeatMode::Off,
            volume: 1.0,
            muted: false,
        }
    }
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

    /// Removes the item with `id`. Returns `true` if the currently playing track changed.
    pub fn remove_id(&mut self, id: u64) -> bool {
        let Some(pos) = self.items.iter().position(|item| item.id == id) else {
            return false;
        };
        let shuffle_pos = if self.shuffle && self.current == Some(pos) {
            self.shuffle_order.iter().position(|&idx| idx == pos)
        } else {
            None
        };
        self.items.remove(pos);
        self.shuffle_order.retain(|&idx| idx != pos);
        for idx in &mut self.shuffle_order {
            if *idx > pos {
                *idx -= 1;
            }
        }
        match self.current {
            Some(cur) if cur == pos => {
                self.current = if self.items.is_empty() {
                    None
                } else if let Some(order_pos) = shuffle_pos {
                    self.shuffle_order
                        .get(order_pos)
                        .or_else(|| self.shuffle_order.last())
                        .copied()
                        .or(Some(0))
                } else {
                    Some(pos.min(self.items.len() - 1))
                };
                true
            }
            Some(cur) if cur > pos => {
                self.current = Some(cur - 1);
                false
            }
            _ => false,
        }
    }

    /// Moves an item from `from` to `to` while preserving `current` and `shuffle_order`.
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return false;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        let remap = |idx: usize| -> usize {
            if idx == from {
                to
            } else if from < to && idx > from && idx <= to {
                idx - 1
            } else if to < from && idx >= to && idx < from {
                idx + 1
            } else {
                idx
            }
        };
        if let Some(cur) = self.current {
            self.current = Some(remap(cur));
        }
        for idx in &mut self.shuffle_order {
            *idx = remap(*idx);
        }
        true
    }

    /// Moves the item identified by `id` into `target_index` (among the remaining items).
    pub fn move_id_to(&mut self, id: u64, target_index: usize) -> bool {
        let Some(from) = self.items.iter().position(|item| item.id == id) else {
            return false;
        };
        let to = target_index.min(self.items.len().saturating_sub(1));
        self.move_item(from, to)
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

    /// Snapshots queue state for persistence.
    pub fn snapshot(&self, position: Duration, volume: f32, muted: bool) -> PersistedState {
        PersistedState {
            paths: self.items.iter().map(|item| item.path.clone()).collect(),
            current: self.current,
            position_ms: u64::try_from(position.as_millis()).unwrap_or(u64::MAX),
            shuffle: self.shuffle,
            repeat: self.repeat,
            volume: volume.clamp(0.0, 1.0),
            muted,
        }
    }

    /// Restores queue state from persisted data, omitting missing files.
    pub fn restore(&mut self, state: &PersistedState) {
        self.clear();
        let mut kept_paths = Vec::new();
        let mut mapped_current = None;
        for (idx, path) in state.paths.iter().enumerate() {
            if path.is_file() {
                if state.current == Some(idx) {
                    mapped_current = Some(kept_paths.len());
                }
                kept_paths.push(path.clone());
            }
        }
        self.append(kept_paths);
        if !self.items.is_empty() {
            self.current = Some(mapped_current.unwrap_or(0));
        }
        self.repeat = state.repeat;
        self.set_shuffle(state.shuffle);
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

/// Loads persisted state from `state_file`, returning `None` if missing or invalid.
pub fn load_state(state_file: &Path) -> Option<PersistedState> {
    let text = fs::read_to_string(state_file).ok()?;
    serde_json::from_str(&text).ok()
}

/// Persists `state` atomically to `state_file`.
pub fn save_state(state_file: &Path, state: &PersistedState) {
    let Ok(bytes) = serde_json::to_vec_pretty(state) else {
        return;
    };
    if let Err(error) = write_whole(state_file, &bytes, WriteOptions::DEFAULT) {
        tracing::warn!(
            "cannot save queue state to {}: {error}",
            state_file.display()
        );
    }
}

enum SaveCommand {
    Write(PersistedState),
    Flush(mpsc::Sender<()>),
    Shutdown,
}

/// Serialized background writer that keeps state persistence off the UI thread
/// while guaranteeing newer snapshots never race behind older ones.
pub struct StateSaver {
    state_file: PathBuf,
    tx: Option<Sender<SaveCommand>>,
    thread: Option<JoinHandle<()>>,
}

impl StateSaver {
    pub fn background(state_file: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let path = state_file.clone();
        let handle = thread::Builder::new()
            .name("pulse-state".to_owned())
            .spawn(move || run_saver(&path, &rx))
            .ok();
        Self {
            state_file,
            tx: handle.as_ref().map(|_| tx),
            thread: handle,
        }
    }

    #[cfg(test)]
    pub fn inline(state_file: PathBuf) -> Self {
        Self {
            state_file,
            tx: None,
            thread: None,
        }
    }

    pub fn save(&self, state: PersistedState) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(SaveCommand::Write(state));
        } else {
            save_state(&self.state_file, &state);
        }
    }

    pub fn save_sync(&self, state: PersistedState) {
        if let Some(tx) = &self.tx {
            let (done_tx, done_rx) = mpsc::channel();
            if tx.send(SaveCommand::Write(state)).is_ok()
                && tx.send(SaveCommand::Flush(done_tx)).is_ok()
            {
                let _ = done_rx.recv();
            }
        } else {
            save_state(&self.state_file, &state);
        }
    }
}

impl Drop for StateSaver {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(SaveCommand::Shutdown);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn run_saver(path: &Path, rx: &mpsc::Receiver<SaveCommand>) {
    while let Ok(cmd) = rx.recv() {
        let mut latest = None;
        let mut flushers = Vec::new();
        let mut shutdown = false;

        let mut absorb = |msg: SaveCommand| match msg {
            SaveCommand::Write(snapshot) => latest = Some(snapshot),
            SaveCommand::Flush(done) => flushers.push(done),
            SaveCommand::Shutdown => shutdown = true,
        };
        absorb(cmd);
        while let Ok(next) = rx.try_recv() {
            absorb(next);
        }
        if let Some(snapshot) = latest {
            save_state(path, &snapshot);
        }
        for done in flushers {
            let _ = done.send(());
        }
        if shutdown {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn append_select_remove_and_clear_update_current_cleanly() {
        let mut queue = Queue::new();
        let ids = queue.append(paths(&["a.flac", "b.flac", "c.flac"]));
        assert_eq!(queue.current_index(), Some(0));
        assert!(queue.select_id(ids[1]));
        assert_eq!(queue.current_index(), Some(1));

        // Removing an earlier item keeps current pointing at the same track.
        assert!(!queue.remove_id(ids[0]));
        assert_eq!(queue.current().map(|item| item.id), Some(ids[1]));

        // Removing the current item advances to the item now at that slot.
        assert!(queue.remove_id(ids[1]));
        assert_eq!(queue.current().map(|item| item.id), Some(ids[2]));

        queue.clear();
        assert!(queue.is_empty());
        assert_eq!(queue.current_index(), None);
    }

    #[test]
    fn move_item_preserves_current_track_identity() {
        let mut queue = Queue::new();
        let ids = queue.append(paths(&["a.mp3", "b.mp3", "c.mp3", "d.mp3"]));
        queue.select_id(ids[1]);
        assert!(queue.move_item(1, 3));
        let order: Vec<u64> = queue.items().iter().map(|item| item.id).collect();
        assert_eq!(order, [ids[0], ids[2], ids[3], ids[1]]);
        assert_eq!(queue.current_index(), Some(3));
        assert_eq!(queue.current().map(|item| item.id), Some(ids[1]));
    }

    #[test]
    fn repeat_modes_control_auto_advance_and_wrap() {
        let mut queue = Queue::new();
        queue.append(paths(&["1.flac", "2.flac"]));

        // Repeat Off stops at the end.
        assert_eq!(queue.advance_next(true), Some(1));
        assert_eq!(queue.advance_next(true), None);
        assert_eq!(queue.step_previous(), Some(0));
        assert_eq!(queue.step_previous(), None);

        // Repeat One repeats current on auto-advance, still steps manually.
        queue.set_repeat(RepeatMode::One);
        assert!(queue.can_go_next());
        assert!(!queue.can_go_previous());
        assert_eq!(queue.advance_next(true), Some(0));
        assert_eq!(queue.advance_next(false), Some(1));
        assert!(!queue.can_go_next());
        assert!(queue.can_go_previous());

        // Repeat Queue wraps both directions.
        queue.set_repeat(RepeatMode::Queue);
        assert!(queue.can_go_next());
        assert!(queue.can_go_previous());
        assert_eq!(queue.advance_next(true), Some(0));
        assert_eq!(queue.step_previous(), Some(1));
    }

    #[test]
    fn removing_current_track_under_shuffle_advances_in_shuffle_order() {
        let mut queue = Queue::new();
        let ids = queue.append(paths(&["1.mp3", "2.mp3", "3.mp3", "4.mp3", "5.mp3"]));
        queue.set_shuffle_with_seed(true, 42);
        let expected_next = queue.index_at_order(1).expect("second shuffled slot");
        assert!(queue.remove_id(ids[0]));
        let expected_after = expected_next - 1;
        assert_eq!(queue.current_index(), Some(expected_after));
    }

    #[test]
    fn shuffle_keeps_current_track_first_and_visits_every_track_once() {
        let mut queue = Queue::new();
        queue.append(paths(&["1.mp3", "2.mp3", "3.mp3", "4.mp3", "5.mp3"]));
        queue.set_shuffle_with_seed(true, 42);

        let mut visited = vec![queue.current_index().unwrap()];
        while let Some(next) = queue.advance_next(true) {
            visited.push(next);
        }
        assert_eq!(visited[0], 0);
        visited.sort_unstable();
        assert_eq!(visited, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn persistence_roundtrips_existing_files_and_filters_missing_ones() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.flac");
        let b = dir.path().join("b.flac");
        let missing = dir.path().join("gone.flac");
        fs::write(&a, b"").unwrap();
        fs::write(&b, b"").unwrap();

        let state_file = dir.path().join("state.json");
        let saved = PersistedState {
            paths: vec![a.clone(), missing, b.clone()],
            current: Some(2),
            position_ms: 12_500,
            shuffle: true,
            repeat: RepeatMode::Queue,
            volume: 0.75,
            muted: true,
        };
        save_state(&state_file, &saved);

        let loaded = load_state(&state_file).expect("state loads");
        assert_eq!(loaded, saved);

        let mut restored = Queue::new();
        restored.restore(&loaded);
        assert_eq!(restored.len(), 2);
        assert_eq!(restored.current().map(|item| item.path.clone()), Some(b));
        assert!(restored.shuffle());
        assert_eq!(restored.repeat(), RepeatMode::Queue);
    }

    #[test]
    fn background_state_saver_persists_latest_snapshot_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let state_file = dir.path().join("async-state.json");
        let saver = StateSaver::background(state_file.clone());
        saver.save(PersistedState {
            volume: 0.2,
            ..PersistedState::default()
        });
        saver.save_sync(PersistedState {
            volume: 0.85,
            muted: true,
            ..PersistedState::default()
        });
        let loaded = load_state(&state_file).expect("saved state loads");
        assert!((loaded.volume - 0.85).abs() < 1e-4);
        assert!(loaded.muted);
    }
}

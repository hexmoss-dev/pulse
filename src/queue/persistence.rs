//! Atomic XDG state persistence for the queue, audio settings, and playlist UI layout.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
};

use meridian_files::{WriteOptions, write_whole};
use serde::{Deserialize, Serialize};

use super::RepeatMode;

/// Serializable state persisted across restarts in `state.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "persisted JSON schema keeps flat boolean flags"
)]
pub struct PersistedState {
    pub paths: Vec<PathBuf>,
    pub current: Option<usize>,
    pub position_ms: u64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub volume: f32,
    pub muted: bool,
    pub playlist_visible: bool,
    pub playlist_detached: bool,
    pub expanded_height: Option<u32>,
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
            playlist_visible: false,
            playlist_detached: false,
            expanded_height: None,
        }
    }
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

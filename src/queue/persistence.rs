//! Atomic XDG state persistence for the queue, audio settings, and playlist UI layout.

use std::{
    fs::OpenOptions,
    io::Read as _,
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
use std::os::unix::fs::OpenOptionsExt as _;

use meridian_files::{WriteOptions, write_whole};
use serde::{Deserialize, Serialize};

use super::RepeatMode;

/// Coalesces bursts of background state saves into one atomic disk write while
/// `save_sync` and `Drop` still flush immediately.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(150);

/// Caps persisted queue state reads so a corrupted or adversarial file cannot
/// exhaust memory at startup.
pub const MAX_QUEUE_STATE_BYTES: u64 = 16 * 1024 * 1024;

/// Linux `O_NONBLOCK` flag so opening a FIFO returns immediately before `fstat` rejects it.
#[cfg(target_os = "linux")]
const O_NONBLOCK: i32 = {
    #[cfg(any(target_arch = "mips", target_arch = "mips64"))]
    {
        0x0080
    }
    #[cfg(any(target_arch = "sparc", target_arch = "sparc64"))]
    {
        0x4000
    }
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips64",
        target_arch = "sparc",
        target_arch = "sparc64"
    )))]
    {
        0o4000
    }
};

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

/// Loads persisted state from `state_file`, returning `None` if missing, non-regular,
/// larger than [`MAX_QUEUE_STATE_BYTES`], or invalid.
pub fn load_state(state_file: &Path) -> Option<PersistedState> {
    load_state_bounded(state_file, MAX_QUEUE_STATE_BYTES)
}

/// Opens `path` with `O_NONBLOCK`, verifies it is a regular file, and reads at
/// most `max_bytes` bytes without blocking on FIFOs or unbounded files.
pub(crate) fn read_regular_bounded(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    let mut open = OpenOptions::new();
    open.read(true);
    #[cfg(target_os = "linux")]
    open.custom_flags(O_NONBLOCK);
    let file = open.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    let initial_cap = usize::try_from(meta.len().min(max_bytes)).unwrap_or(0);
    let mut bytes = Vec::with_capacity(initial_cap);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max_bytes {
        return None;
    }
    Some(bytes)
}

pub(super) fn load_state_bounded(state_file: &Path, max_bytes: u64) -> Option<PersistedState> {
    let bytes = read_regular_bounded(state_file, max_bytes)?;
    serde_json::from_slice(&bytes).ok()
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

#[derive(Default)]
struct SaverBatch {
    latest: Option<PersistedState>,
    flushers: Vec<mpsc::Sender<()>>,
    shutdown: bool,
}

impl SaverBatch {
    fn absorb(&mut self, msg: SaveCommand) {
        match msg {
            SaveCommand::Write(snapshot) => self.latest = Some(snapshot),
            SaveCommand::Flush(done) => self.flushers.push(done),
            SaveCommand::Shutdown => self.shutdown = true,
        }
    }

    fn drain_ready(&mut self, rx: &mpsc::Receiver<SaveCommand>) {
        while let Ok(next) = rx.try_recv() {
            self.absorb(next);
        }
    }

    fn needs_immediate_flush(&self) -> bool {
        !self.flushers.is_empty() || self.shutdown
    }
}

fn run_saver(path: &Path, rx: &mpsc::Receiver<SaveCommand>) {
    while let Ok(cmd) = rx.recv() {
        let mut batch = SaverBatch::default();
        batch.absorb(cmd);
        batch.drain_ready(rx);

        if batch.latest.is_some() && !batch.needs_immediate_flush() {
            let deadline = Instant::now() + SAVE_DEBOUNCE;
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match rx.recv_timeout(remaining) {
                    Ok(next) => {
                        batch.absorb(next);
                        if batch.needs_immediate_flush() {
                            batch.drain_ready(rx);
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => {
                        batch.shutdown = true;
                        break;
                    }
                }
            }
        }

        if let Some(snapshot) = batch.latest {
            save_state(path, &snapshot);
        }
        for done in batch.flushers {
            let _ = done.send(());
        }
        if batch.shutdown {
            break;
        }
    }
}

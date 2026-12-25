//! Background audio playback worker bridging `DecodedAudio` to `PipeWire`
//! (`meridian_media::audio::AudioOutput`) with a lock-free/try-lock PCM tap
//! for live spectrum analysis.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use meridian_media::audio::{AudioError, AudioOutput};

use crate::{
    decode::{DecodeError, DecodedAudio},
    spectrum::FFT_SIZE,
};

/// Keep `PipeWire`'s ring buffer small enough for responsive seek/pause and
/// tightly synced live spectrum visualization.
const TARGET_BUFFER: Duration = Duration::from_millis(80);
const POLL_INTERVAL: Duration = Duration::from_millis(12);
const PCM_TAP_CAPACITY: usize = FFT_SIZE * 2;
const PLAYBACK_NAME: &str = "Pulse";
/// Skip isolated corrupt frames while stopping hangs on malformed files.
const MAX_CONSECUTIVE_DECODE_ERRORS: usize = 64;

/// Events sent from the playback worker to the UI thread.
#[derive(Debug, Clone)]
pub enum EngineEvent {
    Loaded {
        generation: u64,
        duration: Option<Duration>,
    },
    TrackEnded {
        generation: u64,
    },
    Error {
        generation: u64,
        message: String,
    },
}

enum EngineCommand {
    Load {
        path: PathBuf,
        start_position: Duration,
        autoplay: bool,
        generation: u64,
    },
    Play,
    Pause,
    Seek(Duration),
    SetVolume(f32),
    SetMuted(bool),
    Stop,
    Shutdown,
}

struct EngineShared {
    playing: AtomicBool,
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
    sample_rate: AtomicU32,
    generation: AtomicU64,
    pcm_tap: Mutex<VecDeque<f32>>,
}

impl EngineShared {
    fn new() -> Self {
        Self {
            playing: AtomicBool::new(false),
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            sample_rate: AtomicU32::new(48_000),
            generation: AtomicU64::new(0),
            pcm_tap: Mutex::new(VecDeque::with_capacity(PCM_TAP_CAPACITY)),
        }
    }

    fn push_mono(&self, interleaved: &[f32], channels: usize) {
        let channels = channels.max(1);
        let total_frames = interleaved.len() / channels;
        if total_frames == 0 {
            return;
        }
        let skip_frames = total_frames.saturating_sub(PCM_TAP_CAPACITY);
        let slice = &interleaved[skip_frames * channels..total_frames * channels];
        let keep_frames = total_frames - skip_frames;

        let mut tap = self.pcm_tap.lock().unwrap_or_else(PoisonError::into_inner);
        let excess = (tap.len() + keep_frames).saturating_sub(PCM_TAP_CAPACITY);
        if excess >= tap.len() {
            tap.clear();
        } else if excess > 0 {
            tap.drain(..excess);
        }

        match channels {
            1 => tap.extend(slice.iter().copied()),
            2 => tap.extend(
                slice
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&[l, r]| f32::midpoint(l, r)),
            ),
            _ => {
                let inv = 1.0 / channels as f32;
                tap.extend(
                    slice
                        .chunks_exact(channels)
                        .map(|f| f.iter().copied().sum::<f32>() * inv),
                );
            }
        }
    }

    fn clear_tap(&self) {
        self.pcm_tap
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

/// Non-blocking handle to the background audio playback worker.
pub struct AudioEngine {
    shared: Arc<EngineShared>,
    commands: Option<Sender<EngineCommand>>,
    thread: Option<JoinHandle<()>>,
    generation: u64,
}

impl AudioEngine {
    /// Spawns the audio worker thread. `on_event` delivers discrete worker
    /// events back to the UI thread.
    pub fn start(on_event: impl Fn(EngineEvent) + Send + 'static) -> Self {
        let shared = Arc::new(EngineShared::new());
        let (tx, rx) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("pulse-audio".to_owned())
            .spawn(move || run_worker(&worker_shared, &rx, &on_event))
            .ok();
        Self {
            shared,
            commands: handle.as_ref().map(|_| tx),
            thread: handle,
            generation: 0,
        }
    }

    /// Inert engine for headless UI tests where `PipeWire` audio is disabled.
    #[cfg(test)]
    pub fn headless() -> Self {
        Self {
            shared: Arc::new(EngineShared::new()),
            commands: None,
            thread: None,
            generation: 0,
        }
    }

    pub fn load(&mut self, path: PathBuf, start_position: Duration, autoplay: bool) -> u64 {
        self.generation += 1;
        let generation = self.generation;
        self.shared.generation.store(generation, Ordering::Release);
        self.shared.playing.store(autoplay, Ordering::Release);
        self.shared.position_ms.store(
            u64::try_from(start_position.as_millis()).unwrap_or(u64::MAX),
            Ordering::Release,
        );
        self.shared.duration_ms.store(0, Ordering::Release);
        self.shared.clear_tap();
        self.send(EngineCommand::Load {
            path,
            start_position,
            autoplay,
            generation,
        });
        generation
    }

    pub fn play(&self) {
        self.shared.playing.store(true, Ordering::Release);
        self.send(EngineCommand::Play);
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Release);
        self.send(EngineCommand::Pause);
    }

    pub fn seek(&self, position: Duration) {
        self.shared.position_ms.store(
            u64::try_from(position.as_millis()).unwrap_or(u64::MAX),
            Ordering::Release,
        );
        self.shared.clear_tap();
        self.send(EngineCommand::Seek(position));
    }

    pub fn set_volume(&self, volume: f32) {
        self.send(EngineCommand::SetVolume(volume.clamp(0.0, 1.0)));
    }

    pub fn set_muted(&self, muted: bool) {
        self.send(EngineCommand::SetMuted(muted));
    }

    pub fn stop(&mut self) {
        self.generation += 1;
        self.shared
            .generation
            .store(self.generation, Ordering::Release);
        self.shared.playing.store(false, Ordering::Release);
        self.shared.position_ms.store(0, Ordering::Release);
        self.shared.duration_ms.store(0, Ordering::Release);
        self.shared.clear_tap();
        self.send(EngineCommand::Stop);
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn position(&self) -> Duration {
        Duration::from_millis(self.shared.position_ms.load(Ordering::Acquire))
    }

    pub fn sample_rate(&self) -> u32 {
        self.shared.sample_rate.load(Ordering::Acquire)
    }

    /// Copies the latest mono PCM samples into `out` without blocking the UI thread.
    pub fn copy_recent_pcm(&self, out: &mut Vec<f32>) {
        out.clear();
        let Ok(tap) = self.shared.pcm_tap.try_lock() else {
            return;
        };
        let (front, back) = tap.as_slices();
        out.extend_from_slice(front);
        out.extend_from_slice(back);
    }

    /// Injects synthetic PCM samples into the spectrum tap for tests.
    #[cfg(test)]
    pub fn push_test_pcm(&self, samples: &[f32], sample_rate: u32) {
        self.shared
            .sample_rate
            .store(sample_rate, Ordering::Release);
        self.shared.push_mono(samples, 1);
    }

    fn send(&self, cmd: EngineCommand) {
        if let Some(tx) = &self.commands {
            let _ = tx.send(cmd);
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.send(EngineCommand::Shutdown);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

enum OutputState {
    Uninitialized,
    Ready(AudioOutput),
    Unavailable,
}

impl OutputState {
    fn as_ref(&self) -> Option<&AudioOutput> {
        match self {
            Self::Ready(output) => Some(output),
            Self::Uninitialized | Self::Unavailable => None,
        }
    }
}

struct WorkerState {
    audio: Option<DecodedAudio>,
    output: OutputState,
    output_spec: (u32, usize),
    generation: u64,
    playing: bool,
    eof: bool,
    volume: f32,
    muted: bool,
    pending_pcm: VecDeque<f32>,
    decode_buf: Vec<f32>,
    out_buf: Vec<f32>,
}

impl WorkerState {
    fn new() -> Self {
        Self {
            audio: None,
            output: OutputState::Uninitialized,
            output_spec: (0, 0),
            generation: 0,
            playing: false,
            eof: false,
            volume: 1.0,
            muted: false,
            pending_pcm: VecDeque::new(),
            decode_buf: Vec::with_capacity(8192),
            out_buf: Vec::with_capacity(4096),
        }
    }

    fn ensure_output(
        &mut self,
        sample_rate: u32,
        channels: usize,
        paused: bool,
    ) -> Result<(), AudioError> {
        let wanted = (sample_rate, channels);
        if self.output.as_ref().is_some_and(AudioOutput::is_alive) && self.output_spec == wanted {
            return Ok(());
        }
        let already_warned = matches!(self.output, OutputState::Unavailable);
        self.output = OutputState::Uninitialized;
        match AudioOutput::start(PLAYBACK_NAME, sample_rate, channels, paused) {
            Ok(out) => {
                out.set_volume(self.volume);
                out.set_muted(self.muted);
                self.output = OutputState::Ready(out);
                self.output_spec = wanted;
                Ok(())
            }
            Err(error) => {
                if !already_warned {
                    tracing::warn!("PipeWire playback unavailable: {error}");
                }
                self.output = OutputState::Unavailable;
                self.output_spec = (0, 0);
                Err(error)
            }
        }
    }
}

fn run_worker(
    shared: &EngineShared,
    rx: &Receiver<EngineCommand>,
    on_event: &impl Fn(EngineEvent),
) {
    let mut state = WorkerState::new();
    loop {
        let active = state.playing && state.audio.is_some() && state.output.as_ref().is_some();
        let first = if active {
            match rx.recv_timeout(POLL_INTERVAL) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => break,
            }
        };
        if let Some(cmd) = first
            && !dispatch_command(&mut state, shared, cmd, on_event)
        {
            break;
        }
        while let Ok(cmd) = rx.try_recv() {
            if !dispatch_command(&mut state, shared, cmd, on_event) {
                return;
            }
        }
        if state.playing {
            pump_audio(&mut state, shared, on_event);
        }
    }
}

fn dispatch_command(
    state: &mut WorkerState,
    shared: &EngineShared,
    cmd: EngineCommand,
    on_event: &impl Fn(EngineEvent),
) -> bool {
    match cmd {
        EngineCommand::Load {
            path,
            start_position,
            autoplay,
            generation,
        } => {
            load_track(
                state,
                shared,
                &path,
                start_position,
                autoplay,
                generation,
                on_event,
            );
        }
        EngineCommand::Play => {
            if state.output.as_ref().is_none()
                && let Some(audio) = &state.audio
            {
                let (rate, channels) = (audio.sample_rate(), audio.channels());
                if let Err(error) = state.ensure_output(rate, channels, false) {
                    set_worker_playing(state, shared, false);
                    on_event(EngineEvent::Error {
                        generation: state.generation,
                        message: error.to_string(),
                    });
                    return true;
                }
            }
            set_worker_playing(state, shared, true);
        }
        EngineCommand::Pause => set_worker_playing(state, shared, false),
        EngineCommand::Seek(position) => seek_track(state, shared, position),
        EngineCommand::SetVolume(volume) => {
            state.volume = volume;
            if let Some(output) = state.output.as_ref() {
                output.set_volume(volume);
            }
        }
        EngineCommand::SetMuted(muted) => {
            state.muted = muted;
            if let Some(output) = state.output.as_ref() {
                output.set_muted(muted);
            }
        }
        EngineCommand::Stop => stop_worker(state),
        EngineCommand::Shutdown => return false,
    }
    true
}

fn set_worker_playing(state: &mut WorkerState, shared: &EngineShared, play: bool) {
    state.playing = play && state.audio.is_some() && state.output.as_ref().is_some();
    shared.playing.store(state.playing, Ordering::Release);
    if let Some(output) = state.output.as_ref() {
        output.set_paused(!state.playing);
    }
}

fn stop_worker(state: &mut WorkerState) {
    state.audio = None;
    state.playing = false;
    state.eof = false;
    state.pending_pcm.clear();
    if let Some(output) = state.output.as_ref() {
        output.set_paused(true);
        output.reset(Duration::ZERO);
    }
}

fn load_track(
    state: &mut WorkerState,
    shared: &EngineShared,
    path: &Path,
    start_position: Duration,
    autoplay: bool,
    generation: u64,
    on_event: &impl Fn(EngineEvent),
) {
    state.generation = generation;
    state.pending_pcm.clear();
    state.eof = false;
    let mut decoded = match DecodedAudio::open(path) {
        Ok(audio) => audio,
        Err(error) => {
            state.audio = None;
            set_worker_playing(state, shared, false);
            on_event(EngineEvent::Error {
                generation,
                message: error.to_string(),
            });
            return;
        }
    };
    let landed = if start_position > Duration::ZERO {
        decoded.seek(start_position).unwrap_or(Duration::ZERO)
    } else {
        Duration::ZERO
    };
    let (duration, output_err) = publish_loaded_track(state, shared, decoded, landed, autoplay);
    on_event(EngineEvent::Loaded {
        generation,
        duration,
    });
    if autoplay && let Some(error) = output_err {
        on_event(EngineEvent::Error {
            generation,
            message: error.to_string(),
        });
    }
}

fn publish_loaded_track(
    state: &mut WorkerState,
    shared: &EngineShared,
    decoded: DecodedAudio,
    landed: Duration,
    autoplay: bool,
) -> (Option<Duration>, Option<AudioError>) {
    let sample_rate = decoded.sample_rate();
    let channels = decoded.channels();
    let duration = decoded.duration();
    shared.sample_rate.store(sample_rate, Ordering::Release);
    shared.duration_ms.store(
        duration.map_or(0, |dur| u64::try_from(dur.as_millis()).unwrap_or(u64::MAX)),
        Ordering::Release,
    );
    shared.position_ms.store(
        u64::try_from(landed.as_millis()).unwrap_or(u64::MAX),
        Ordering::Release,
    );
    let output_err = state.ensure_output(sample_rate, channels, !autoplay).err();
    let active = autoplay && state.output.as_ref().is_some();
    if let Some(output) = state.output.as_ref() {
        output.reset(landed);
        output.set_paused(!active);
    }
    state.audio = Some(decoded);
    state.playing = active;
    shared.playing.store(active, Ordering::Release);
    (duration, output_err)
}

fn seek_track(state: &mut WorkerState, shared: &EngineShared, position: Duration) {
    let Some(audio) = &mut state.audio else {
        return;
    };
    state.pending_pcm.clear();
    state.eof = false;
    match audio.seek(position) {
        Ok(landed) => {
            if let Some(output) = state.output.as_ref() {
                output.reset(landed);
            }
            shared.position_ms.store(
                u64::try_from(landed.as_millis()).unwrap_or(u64::MAX),
                Ordering::Release,
            );
        }
        Err(error) => {
            tracing::debug!("seek failed: {error}");
        }
    }
}

fn pump_audio(state: &mut WorkerState, shared: &EngineShared, on_event: &impl Fn(EngineEvent)) {
    let alive = state.output.as_ref().is_some_and(AudioOutput::is_alive);
    if !alive {
        let Some(audio) = &state.audio else {
            set_worker_playing(state, shared, false);
            return;
        };
        let (rate, channels) = (audio.sample_rate(), audio.channels());
        if let Err(error) = state.ensure_output(rate, channels, !state.playing) {
            set_worker_playing(state, shared, false);
            on_event(EngineEvent::Error {
                generation: state.generation,
                message: error.to_string(),
            });
            return;
        }
        let resumed = Duration::from_millis(shared.position_ms.load(Ordering::Acquire));
        if let Some(output) = state.output.as_ref() {
            output.reset(resumed);
            output.set_paused(!state.playing);
        }
    }
    let Some(output) = state.output.as_ref() else {
        return;
    };
    let pos = output.position();
    shared.position_ms.store(
        u64::try_from(pos.as_millis()).unwrap_or(u64::MAX),
        Ordering::Release,
    );

    while state
        .output
        .as_ref()
        .is_some_and(|out| out.queued_duration() < TARGET_BUFFER)
    {
        if state.pending_pcm.is_empty()
            && !state.eof
            && !refill_pending_pcm(state, shared, on_event)
        {
            return;
        }
        if !push_chunk_to_output(state, shared) {
            break;
        }
    }

    let drained = state
        .output
        .as_ref()
        .is_some_and(|out| out.queued_duration() == Duration::ZERO);
    if state.eof && state.pending_pcm.is_empty() && drained {
        set_worker_playing(state, shared, false);
        on_event(EngineEvent::TrackEnded {
            generation: state.generation,
        });
    }
}

fn refill_pending_pcm(
    state: &mut WorkerState,
    shared: &EngineShared,
    on_event: &impl Fn(EngineEvent),
) -> bool {
    let mut consecutive_errors = 0_usize;
    loop {
        let Some(audio) = &mut state.audio else {
            return false;
        };
        state.decode_buf.clear();
        match audio.decode_next(&mut state.decode_buf) {
            Ok(Some(_)) => {
                if state.decode_buf.is_empty() {
                    continue;
                }
                state.pending_pcm.extend(state.decode_buf.iter().copied());
                return true;
            }
            Ok(None) => {
                state.eof = true;
                return true;
            }
            Err(DecodeError::Media(AudioError::Symphonia(
                symphonia::core::errors::Error::DecodeError(msg),
            ))) => {
                consecutive_errors += 1;
                if consecutive_errors >= MAX_CONSECUTIVE_DECODE_ERRORS {
                    set_worker_playing(state, shared, false);
                    on_event(EngineEvent::Error {
                        generation: state.generation,
                        message: msg.to_owned(),
                    });
                    return false;
                }
            }
            Err(error) => {
                set_worker_playing(state, shared, false);
                on_event(EngineEvent::Error {
                    generation: state.generation,
                    message: error.to_string(),
                });
                return false;
            }
        }
    }
}

fn push_chunk_to_output(state: &mut WorkerState, shared: &EngineShared) -> bool {
    let Some(output) = state.output.as_ref() else {
        return false;
    };
    if state.pending_pcm.is_empty() {
        return false;
    }
    let channels = state.output_spec.1.max(1);
    let sample_rate = state.output_spec.0.max(8_000);
    let chunk_frames = ((sample_rate as usize) * 20 / 1000).max(256);
    let take = (chunk_frames * channels).min(state.pending_pcm.len());
    let aligned = take - (take % channels);
    if aligned == 0 {
        return false;
    }
    state.out_buf.clear();
    state.out_buf.extend(state.pending_pcm.drain(..aligned));
    output.push(&state.out_buf);
    shared.push_mono(&state.out_buf, channels);
    true
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    const MP3_HEADER: [u8; 4] = [0xff, 0xfb, 0x90, 0xc0];
    const MP3_FRAME_BYTES: usize = 417;

    fn mp3_frame(main_data_begin: u16) -> Vec<u8> {
        let mut frame = MP3_HEADER.to_vec();
        frame.resize(MP3_FRAME_BYTES, 0);
        let bytes = (main_data_begin << 7).to_be_bytes();
        frame[4] = bytes[0];
        frame[5] = bytes[1];
        frame
    }

    fn write_temp_mp3(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut file = tempfile::Builder::new()
            .suffix(".mp3")
            .tempfile()
            .expect("temp mp3 created");
        file.write_all(bytes).expect("temp mp3 written");
        file.flush().expect("temp mp3 flushed");
        file
    }

    fn seeked_mp3_state(bytes: &[u8]) -> (tempfile::NamedTempFile, WorkerState, EngineShared) {
        let file = write_temp_mp3(bytes);
        let mut audio = DecodedAudio::open(file.path()).expect("opens mp3");
        audio.seek(Duration::from_millis(80)).expect("seeks mp3");
        let mut state = WorkerState::new();
        state.audio = Some(audio);
        (file, state, EngineShared::new())
    }

    #[test]
    fn refill_pending_pcm_skips_empty_pre_target_packets_after_seek() {
        let mut bytes = mp3_frame(0).repeat(3);
        bytes.extend(mp3_frame(500));
        bytes.extend(mp3_frame(0));
        let (_file, mut state, shared) = seeked_mp3_state(&bytes);

        assert!(refill_pending_pcm(&mut state, &shared, &|_| {}));
        assert!(!state.eof);
        assert_eq!(state.pending_pcm.len(), 1152 - 72);
    }

    #[test]
    fn refill_pending_pcm_marks_eof_when_pre_target_packets_end_before_target() {
        let mut bytes = mp3_frame(0).repeat(3);
        bytes.extend_from_slice(&mp3_frame(500)[..10]);
        let (_file, mut state, shared) = seeked_mp3_state(&bytes);
        let events = Mutex::new(Vec::new());

        assert!(refill_pending_pcm(&mut state, &shared, &|event| {
            events.lock().expect("event lock").push(event);
        }));
        assert!(state.eof);
        assert!(state.pending_pcm.is_empty());
        assert!(events.lock().expect("event lock").is_empty());
    }
}

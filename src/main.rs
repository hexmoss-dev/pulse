//! Pulse: audio player of the Meridian desktop with a live spectrum over an
//! interactive whole-track waveform seek bar, queue persistence, and MPRIS2.

mod decode;
mod engine;
mod i18n;
mod library;
mod metadata;
mod mpris;
mod queue;
mod spectrum;
mod ui;
mod waveform;

use std::{
    cell::Cell,
    collections::HashMap,
    path::PathBuf,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use meridian_toolkit::{files, prelude::*};

use crate::{
    engine::{AudioEngine, EngineEvent},
    metadata::{CoverArt, TrackMeta},
    mpris::{MprisCommand, MprisService, MprisState, PlaybackStatus},
    queue::{Queue, QueueItem, StateSaver},
    spectrum::{SPECTRUM_BARS, SpectrumAnalyzer},
    waveform::Waveform,
};

const ID: &str = "io.github.meridian_de.pulse";
const SPECTRUM_TICK: Duration = Duration::from_millis(25);
const SEEK_STEP: Duration = Duration::from_secs(5);
const RESTART_THRESHOLD: Duration = Duration::from_secs(3);
const VOLUME_STEP: f32 = 0.05;
const QUEUE_PANEL_MIN: f32 = 280.0;
const QUEUE_PANEL_MAX: f32 = 380.0;
const COMPACT_PAGE_WIDTH_MAX: f32 = 420.0;
const COMPACT_PAGE_HEIGHT_MAX: f32 = 540.0;
const ULTRA_COMPACT_PAGE_HEIGHT_MAX: f32 = 340.0;
const META_BATCH_SIZE: usize = 16;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DropState {
    #[default]
    Idle,
    Hovering,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeightTier {
    #[default]
    Regular,
    Compact,
    UltraCompact,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StageLayout {
    pub compact_width: bool,
    pub height_tier: HeightTier,
}

impl StageLayout {
    pub fn from_page_size(width: f32, height: f32) -> Self {
        let compact_width = width.is_finite() && width > 0.0 && width <= COMPACT_PAGE_WIDTH_MAX;
        let height_tier = if height.is_finite() && height > 0.0 {
            if height < ULTRA_COMPACT_PAGE_HEIGHT_MAX {
                HeightTier::UltraCompact
            } else if height < COMPACT_PAGE_HEIGHT_MAX {
                HeightTier::Compact
            } else {
                HeightTier::Regular
            }
        } else {
            HeightTier::Regular
        };
        Self {
            compact_width,
            height_tier,
        }
    }
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::builder()
                .with_default_directive(tracing_subscriber::filter::LevelFilter::WARN.into())
                .from_env_lossy(),
        )
        .with_writer(std::io::stderr)
        .init();

    let translators = tr!("translator-credits");
    let translators = if translators == "translator-credits" {
        String::new()
    } else {
        translators
    };
    let about = About::default()
        .icon(ID)
        .name("Pulse")
        .version(env!("CARGO_PKG_VERSION"))
        .developer("sachesi")
        .website("https://github.com/meridian-de/pulse")
        .issues("https://github.com/meridian-de/pulse/issues")
        .license("GPL-3.0-or-later")
        .copyright("© sachesi")
        .comments(tr!("about-summary"))
        .translators(translators);

    Program::new(ID)
        .name("Pulse")
        .size(900, 620)
        .min_size(360, 420)
        .about(about)
        .on_open(open_targets)
        .run(|sender| Pulse::new(sender, default_state_file(), default_cache_dir()))
}

fn open_targets(targets: &[OpenTarget]) -> Vec<Message> {
    let paths: Vec<PathBuf> = targets
        .iter()
        .filter_map(|target| match target {
            OpenTarget::Path(path) => Some(path.clone()),
            OpenTarget::Uri(_) => None,
        })
        .collect();
    if paths.is_empty() {
        Vec::new()
    } else {
        vec![Message::OpenPaths {
            paths,
            replace: true,
        }]
    }
}

#[derive(Clone)]
pub enum Message {
    OpenPaths {
        paths: Vec<PathBuf>,
        replace: bool,
    },
    CollectedPaths {
        generation: u64,
        paths: Vec<PathBuf>,
        replace: bool,
    },
    ChooseFiles {
        replace: bool,
    },
    ChooseFolder {
        replace: bool,
    },
    Chosen {
        replace: bool,
        result: Result<Vec<PathBuf>, String>,
    },
    MetaBatch(Vec<(u64, PathBuf, TrackMeta)>),
    WaveformReady {
        path: PathBuf,
        waveform: Option<Waveform>,
    },
    DropHover(bool),
    DropFiles(Vec<PathBuf>),
    Engine(EngineEvent),
    Mpris(MprisCommand),
    TogglePlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    SelectTrack(u64),
    RemoveTrack(u64),
    MoveTrack(u64, isize),
    QueueReorder(ReorderEvent<u64>),
    ClearQueue,
    ToggleShuffle,
    CycleRepeat,
    SetVolume(f32),
    ScrubVolume(f32, bool),
    AdjustVolume(f32),
    ToggleMute,
    Scrub(f32, bool),
    CancelScrub,
    SeekBy(i64),
    ToggleQueue,
    StageSized(f32, f32),
    WindowChanged(WindowGeometry),
    SpectrumTick,
    CloseRequested,
    #[cfg(test)]
    TestPlaced(&'static str, Placed),
}

pub struct Pulse {
    sender: Sender<Message>,
    engine: AudioEngine,
    mpris: MprisService,
    state_file: PathBuf,
    state_saver: StateSaver,
    cache_dir: PathBuf,
    pub(crate) queue: Queue,
    pub(crate) spectrum_handle: LevelsHandle,
    spectrum: SpectrumAnalyzer,
    spectrum_timer: Option<Timer>,
    pcm_scratch: Vec<f32>,
    covers: HashMap<PathBuf, CoverArt>,
    cover_blobs: HashMap<u64, Arc<[u8]>>,
    waveforms: HashMap<PathBuf, Waveform>,
    waveform_segments: HashMap<PathBuf, Vec<Segment>>,
    placeholder_segments: Vec<Segment>,
    waveform_task: Option<Task>,
    waveform_cancel: Arc<AtomicBool>,
    meta_cancel: Arc<AtomicBool>,
    open_generation: u64,
    choosing: Option<Task>,
    pub(crate) reorder: Reorder<u64>,
    pub(crate) queue_open: bool,
    pub(crate) volume: f32,
    last_nonzero_volume: f32,
    pub(crate) muted: bool,
    pub(crate) drop_state: DropState,
    pub(crate) layout: Option<StageLayout>,
    stage_width: Option<f32>,
    window_height: Option<f32>,
    toolbar_height: Cell<f32>,
    status: PlaybackStatus,
    scrubbing: Option<f32>,
    displayed_second: u64,
    prev_restart_ready: bool,
    last_position: Duration,
    suspended: Cell<bool>,
    #[cfg(test)]
    pub(crate) test_places: HashMap<&'static str, Placed>,
}

impl Pulse {
    fn new(sender: Sender<Message>, state_file: PathBuf, cache_dir: PathBuf) -> Self {
        let engine_sender = sender.remote();
        let engine = AudioEngine::start(move |event| {
            let _ = engine_sender.send(Message::Engine(event));
        });
        let mpris_sender = sender.remote();
        let mpris = MprisService::start(move |cmd| {
            let _ = mpris_sender.send(Message::Mpris(cmd));
        });
        let state_saver = StateSaver::background(state_file.clone());
        Self::with_backends(sender, engine, mpris, state_file, state_saver, cache_dir)
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(
        sender: Sender<Message>,
        state_file: PathBuf,
        cache_dir: PathBuf,
    ) -> Self {
        let state_saver = StateSaver::inline(state_file.clone());
        Self::with_backends(
            sender,
            AudioEngine::headless(),
            MprisService::disabled(),
            state_file,
            state_saver,
            cache_dir,
        )
    }

    fn with_backends(
        sender: Sender<Message>,
        engine: AudioEngine,
        mpris: MprisService,
        state_file: PathBuf,
        state_saver: StateSaver,
        cache_dir: PathBuf,
    ) -> Self {
        let mut pulse = Self {
            sender,
            engine,
            mpris,
            state_file,
            state_saver,
            cache_dir,
            queue: Queue::new(),
            spectrum_handle: LevelsHandle::new(SPECTRUM_BARS),
            spectrum: SpectrumAnalyzer::new(),
            spectrum_timer: None,
            pcm_scratch: Vec::with_capacity(2048),
            covers: HashMap::new(),
            cover_blobs: HashMap::new(),
            waveforms: HashMap::new(),
            waveform_segments: HashMap::new(),
            placeholder_segments: ui::placeholder_waveform_segments(),
            waveform_task: None,
            waveform_cancel: Arc::new(AtomicBool::new(false)),
            meta_cancel: Arc::new(AtomicBool::new(false)),
            open_generation: 0,
            choosing: None,
            reorder: Reorder::new(),
            queue_open: false,
            volume: 1.0,
            last_nonzero_volume: 1.0,
            muted: false,
            drop_state: DropState::Idle,
            layout: None,
            stage_width: None,
            window_height: None,
            toolbar_height: Cell::new(meridian_toolkit::toolbar_height(1.0)),
            status: PlaybackStatus::Stopped,
            scrubbing: None,
            displayed_second: 0,
            prev_restart_ready: false,
            last_position: Duration::ZERO,
            suspended: Cell::new(false),
            #[cfg(test)]
            test_places: HashMap::new(),
        };
        pulse.restore_persisted();
        pulse
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.status == PlaybackStatus::Playing
    }

    pub(crate) fn current_cover(&self) -> Option<&CoverArt> {
        let path = &self.queue.current()?.path;
        self.covers.get(path)
    }

    #[cfg(test)]
    pub(crate) fn current_waveform_bins(&self) -> Option<&[f32]> {
        let path = &self.queue.current()?.path;
        self.waveforms.get(path).map(|wf| wf.bins.as_slice())
    }

    pub(crate) fn current_waveform_segments(&self) -> &[Segment] {
        self.queue
            .current()
            .and_then(|track| self.waveform_segments.get(&track.path))
            .map_or(&self.placeholder_segments, Vec::as_slice)
    }

    pub(crate) fn current_duration(&self, track: &QueueItem) -> Duration {
        if let Some(wf) = self.waveforms.get(&track.path)
            && !wf.duration.is_zero()
        {
            return wf.duration;
        }
        track.duration.unwrap_or(Duration::ZERO)
    }

    pub(crate) fn displayed_position(&self, duration: Duration) -> Duration {
        if let Some(share) = self.scrubbing
            && share.is_finite()
        {
            return duration.mul_f32(share.clamp(0.0, 1.0));
        }
        if self.is_playing() {
            self.engine.position()
        } else {
            self.last_position
        }
    }

    pub(crate) fn can_step_previous(&self) -> bool {
        self.queue.can_go_previous() || self.current_position() > RESTART_THRESHOLD
    }

    fn current_position(&self) -> Duration {
        if self.is_playing() {
            self.engine.position()
        } else {
            self.last_position
        }
    }

    fn restore_persisted(&mut self) {
        let Some(saved) = queue::load_state(&self.state_file) else {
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
        self.engine.set_volume(self.volume);
        self.engine.set_muted(self.muted);
        self.queue.restore(&saved);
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
        self.spawn_meta_batch(ids, priority_id);
        let resume = Duration::from_millis(saved.position_ms);
        self.load_current(resume, false);
    }

    fn persist_state(&self) {
        let snapshot = self
            .queue
            .snapshot(self.current_position(), self.volume, self.muted);
        self.state_saver.save(snapshot);
    }

    fn persist_state_sync(&self) {
        let snapshot = self
            .queue
            .snapshot(self.current_position(), self.volume, self.muted);
        self.state_saver.save_sync(snapshot);
    }

    fn sync_mpris(&self) {
        let current = self.queue.current();
        let duration = current.map_or(Duration::ZERO, |item| self.current_duration(item));
        let cover_path = current
            .and_then(|item| self.covers.get(&item.path))
            .and_then(|cover| cover.cached_path.clone());
        self.mpris.set_position(self.current_position());
        let state = MprisState {
            status: self.status,
            track_id: current.map_or(0, |item| item.id),
            title: current.map_or_else(String::new, |item| item.title.clone()),
            artist: current.and_then(|item| item.artist.clone()),
            album: current.and_then(|item| item.album.clone()),
            cover_path,
            duration,
            effective_volume: if self.muted { 0.0 } else { self.volume },
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat(),
            can_go_next: self.queue.can_go_next(),
            can_go_previous: self.can_step_previous(),
        };
        self.mpris.update(state);
    }

    fn load_current(&mut self, start_position: Duration, autoplay: bool) {
        let Some(track) = self.queue.current().cloned() else {
            self.stop_playback();
            return;
        };
        self.scrubbing = None;
        self.last_position = start_position;
        self.displayed_second = start_position.as_secs();
        self.prev_restart_ready = start_position > RESTART_THRESHOLD;
        self.status = if autoplay {
            PlaybackStatus::Playing
        } else {
            PlaybackStatus::Paused
        };
        self.engine
            .load(track.path.clone(), start_position, autoplay);
        self.ensure_waveform(track.path);
        self.update_spectrum_driver();
        self.sync_mpris();
        self.persist_state();
    }

    fn stop_playback(&mut self) {
        self.cancel_waveform_task();
        self.status = PlaybackStatus::Stopped;
        self.scrubbing = None;
        self.last_position = Duration::ZERO;
        self.displayed_second = 0;
        self.prev_restart_ready = false;
        self.engine.stop();
        self.park_spectrum_immediately();
        self.sync_mpris();
        self.persist_state();
    }

    fn cancel_meta_reads(&mut self) {
        self.meta_cancel.store(true, Ordering::Release);
        self.meta_cancel = Arc::new(AtomicBool::new(false));
    }

    fn cancel_waveform_task(&mut self) {
        self.waveform_cancel.store(true, Ordering::Release);
        self.waveform_cancel = Arc::new(AtomicBool::new(false));
        self.waveform_task = None;
    }

    fn spawn_meta_batch(&self, mut items: Vec<(u64, PathBuf)>, priority_id: Option<u64>) {
        if items.is_empty() {
            return;
        }
        if let Some(pid) = priority_id
            && let Some(pos) = items.iter().position(|(id, _)| *id == pid)
            && pos > 0
        {
            let first = items.remove(pos);
            items.insert(0, first);
        }
        let cache = self.cache_dir.clone();
        let cancel = Arc::clone(&self.meta_cancel);
        let remote = self.sender.remote();
        meridian_loop::spawn_off_thread(move || {
            let mut iter = items.into_iter();
            if let Some((id, path)) = iter.next() {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let meta = metadata::read_track_meta(&path, Some(&cache));
                if !remote.send(Message::MetaBatch(vec![(id, path, meta)])) {
                    return;
                }
            }
            let mut chunk = Vec::with_capacity(META_BATCH_SIZE);
            for (id, path) in iter {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let meta = metadata::read_track_meta(&path, Some(&cache));
                chunk.push((id, path, meta));
                if chunk.len() >= META_BATCH_SIZE {
                    let batch = std::mem::replace(&mut chunk, Vec::with_capacity(META_BATCH_SIZE));
                    if !remote.send(Message::MetaBatch(batch)) {
                        return;
                    }
                }
            }
            if !chunk.is_empty() && !cancel.load(Ordering::Acquire) {
                let _ = remote.send(Message::MetaBatch(chunk));
            }
        });
    }

    fn ensure_waveform(&mut self, path: PathBuf) {
        self.cancel_waveform_task();
        if self.waveforms.contains_key(&path) {
            return;
        }
        let cache = self.cache_dir.clone();
        let cancel = Arc::clone(&self.waveform_cancel);
        self.waveform_task = Some(self.sender.spawn_blocking(move || {
            match waveform::load_or_compute_cancelable(&path, &cache, &cancel) {
                Ok(waveform) => Message::WaveformReady { path, waveform },
                Err(error) => {
                    tracing::debug!("waveform decode failed for {}: {error}", path.display());
                    Message::WaveformReady {
                        path,
                        waveform: None,
                    }
                }
            }
        }));
    }

    fn retain_cached_for_queue(&mut self) {
        let queued: std::collections::HashSet<&std::path::Path> = self
            .queue
            .items()
            .iter()
            .map(|item| item.path.as_path())
            .collect();
        self.covers
            .retain(|path, _| queued.contains(path.as_path()));
        let active_hashes: std::collections::HashSet<u64> = self
            .covers
            .values()
            .map(|cover| cover.content_hash)
            .collect();
        self.cover_blobs
            .retain(|hash, _| active_hashes.contains(hash));
        self.waveforms
            .retain(|path, _| queued.contains(path.as_path()));
        self.waveform_segments
            .retain(|path, _| queued.contains(path.as_path()));
    }

    fn update_spectrum_driver(&mut self) {
        if self.suspended.get() {
            self.park_spectrum_immediately();
            return;
        }
        if self.is_playing() || self.spectrum.bars().iter().any(|&v| v > 0.0) {
            self.schedule_spectrum_tick();
        } else {
            self.spectrum_timer = None;
            self.spectrum_handle.clear();
        }
    }

    fn park_spectrum_immediately(&mut self) {
        self.spectrum_timer = None;
        self.spectrum.reset();
        self.spectrum_handle.clear();
    }

    fn schedule_spectrum_tick(&mut self) {
        self.spectrum_timer = Some(self.sender.after(SPECTRUM_TICK, Message::SpectrumTick));
    }

    fn step_spectrum(&mut self) -> bool {
        if self.suspended.get() {
            self.park_spectrum_immediately();
            return false;
        }
        if self.is_playing() {
            self.engine.copy_recent_pcm(&mut self.pcm_scratch);
            let rate = self.engine.sample_rate();
            let bars = self.spectrum.analyze(&self.pcm_scratch, rate);
            self.spectrum_handle.set(bars);
            self.schedule_spectrum_tick();

            let pos = self.engine.position();
            self.last_position = pos;
            self.mpris.set_position(pos);
            let restart_ready = pos > RESTART_THRESHOLD;
            if restart_ready != self.prev_restart_ready {
                self.prev_restart_ready = restart_ready;
                self.sync_mpris();
            }
            let secs = pos.as_secs();
            if secs != self.displayed_second {
                self.displayed_second = secs;
                return true;
            }
            return false;
        }
        let still_decaying = self.spectrum.decay();
        if still_decaying {
            self.spectrum_handle.set(self.spectrum.bars());
            self.schedule_spectrum_tick();
        } else {
            self.spectrum_timer = None;
            self.spectrum_handle.clear();
        }
        false
    }

    fn apply(&mut self, message: Message) -> bool {
        match message {
            Message::SpectrumTick => return self.step_spectrum(),
            Message::OpenPaths { paths, replace } => {
                if replace {
                    self.open_generation = self.open_generation.wrapping_add(1);
                }
                let generation = self.open_generation;
                self.sender
                    .spawn_blocking(move || Message::CollectedPaths {
                        generation,
                        paths: library::collect_audio_paths(&paths),
                        replace,
                    })
                    .detach();
                return false;
            }
            Message::CollectedPaths {
                generation,
                paths,
                replace,
            } => {
                if generation != self.open_generation {
                    return false;
                }
                self.add_collected(paths, replace);
            }
            Message::ChooseFiles { replace } => {
                self.open_chooser(false, replace);
                return false;
            }
            Message::ChooseFolder { replace } => {
                self.open_chooser(true, replace);
                return false;
            }
            Message::Chosen { replace, result } => {
                self.choosing = None;
                match result {
                    Ok(paths) if !paths.is_empty() => {
                        return self.apply(Message::OpenPaths { paths, replace });
                    }
                    Ok(_) => return false,
                    Err(error) => {
                        self.sender.toast(tr!("toast-cannot-choose", error = error));
                    }
                }
            }
            Message::MetaBatch(batch) => return self.apply_meta_batch(batch),
            Message::WaveformReady { path, waveform } => {
                let Some(waveform) = waveform else {
                    return false;
                };
                if !self.queue.items().iter().any(|item| item.path == path) {
                    return false;
                }
                if !waveform.duration.is_zero() {
                    self.queue
                        .update_duration_for_path(&path, waveform.duration);
                }
                let segments = ui::waveform_segments(&waveform.bins);
                self.waveform_segments.insert(path.clone(), segments);
                self.waveforms.insert(path, waveform);
                self.sync_mpris();
            }
            Message::DropHover(hovered) => {
                let next = if hovered {
                    DropState::Hovering
                } else {
                    DropState::Idle
                };
                if self.drop_state == next {
                    return false;
                }
                self.drop_state = next;
            }
            Message::DropFiles(paths) => {
                let had_hover = self.drop_state == DropState::Hovering;
                self.drop_state = DropState::Idle;
                if !paths.is_empty() {
                    let generation = self.open_generation;
                    self.sender
                        .spawn_blocking(move || Message::CollectedPaths {
                            generation,
                            paths: library::collect_audio_paths(&paths),
                            replace: false,
                        })
                        .detach();
                }
                return had_hover;
            }
            Message::Engine(event) => return self.apply_engine_event(event),
            Message::Mpris(cmd) => return self.apply_mpris_command(cmd),
            other => return self.apply_control(other),
        }
        true
    }

    fn apply_control(&mut self, message: Message) -> bool {
        match message {
            Message::TogglePlayPause => self.toggle_play_pause(),
            Message::Play => self.set_playing(true),
            Message::Pause => self.set_playing(false),
            Message::Stop => self.stop_playback(),
            Message::Next => self.go_next(false),
            Message::Previous => self.go_previous(),
            Message::ToggleShuffle => {
                self.queue.set_shuffle(!self.queue.shuffle());
                self.sync_mpris();
                self.persist_state();
            }
            Message::CycleRepeat => {
                self.queue.cycle_repeat();
                self.sync_mpris();
                self.persist_state();
            }
            Message::SetVolume(value) => self.set_volume(value, true),
            Message::ScrubVolume(value, held) => self.set_volume(value, !held),
            Message::AdjustVolume(delta) => self.set_volume(self.volume + delta, true),
            Message::ToggleMute => self.toggle_mute(),
            Message::Scrub(share, held) => self.apply_scrub(share, held),
            Message::CancelScrub => {
                if self.scrubbing.take().is_none() {
                    return false;
                }
            }
            Message::SeekBy(delta_secs) => self.seek_relative(delta_secs),
            other => return self.apply_queue_and_window(other),
        }
        true
    }

    fn apply_queue_and_window(&mut self, message: Message) -> bool {
        match message {
            Message::SelectTrack(id) => {
                if self.queue.select_id(id) {
                    self.load_current(Duration::ZERO, true);
                }
            }
            Message::RemoveTrack(id) => self.remove_track(id),
            Message::MoveTrack(id, delta) => return self.move_track_by(id, delta),
            Message::QueueReorder(event) => return self.apply_reorder(&event),
            Message::ClearQueue => {
                if self.queue.is_empty() {
                    return false;
                }
                self.open_generation = self.open_generation.wrapping_add(1);
                self.cancel_meta_reads();
                self.queue.clear();
                self.retain_cached_for_queue();
                self.stop_playback();
                self.sender.toast(tr!("toast-queue-cleared"));
            }
            Message::ToggleQueue => self.queue_open = !self.queue_open,
            Message::StageSized(width, height) => return self.apply_stage_sized(width, height),
            Message::WindowChanged(geometry) => return self.apply_window_changed(&geometry),
            Message::CloseRequested => {
                self.persist_state_sync();
                self.sender.close();
                return false;
            }
            #[cfg(test)]
            Message::TestPlaced(name, placed) => {
                self.test_places.insert(name, placed);
                return false;
            }
            _ => return false,
        }
        true
    }

    fn add_collected(&mut self, paths: Vec<PathBuf>, replace: bool) {
        if paths.is_empty() {
            self.sender.toast(tr!("toast-no-audio-found"));
            return;
        }
        let was_empty = self.queue.is_empty();
        let added = if replace {
            self.cancel_meta_reads();
            let added = self.queue.replace(paths, 0);
            self.retain_cached_for_queue();
            added
        } else {
            self.queue.append(paths)
        };
        let to_read: Vec<(u64, PathBuf)> = self
            .queue
            .items()
            .iter()
            .filter(|item| added.contains(&item.id))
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
    }

    fn open_chooser(&mut self, folder: bool, replace: bool) {
        let asked = if folder {
            files::Asked::new(tr!("dialog-open-folder")).folder(true)
        } else {
            files::Asked::new(tr!("dialog-open-files"))
                .multiple(true)
                .filter(tr!("filter-audio"), ["audio/*"])
        };
        self.choosing = Some(self.sender.spawn(async move {
            let result = files::open(asked).await.map_err(|err| err.to_string());
            Message::Chosen { replace, result }
        }));
    }

    fn apply_meta_batch(&mut self, batch: Vec<(u64, PathBuf, TrackMeta)>) -> bool {
        let current_id = self.queue.current().map(|item| item.id);
        let mut current_touched = false;
        for (id, path, meta) in batch {
            if current_id == Some(id) {
                current_touched = true;
            }
            self.queue
                .update_meta(id, meta.title, meta.artist, meta.album, meta.duration);
            if let Some(mut cover) = meta.cover {
                let shared_bytes = self
                    .cover_blobs
                    .entry(cover.content_hash)
                    .or_insert_with(|| Arc::clone(&cover.bytes));
                cover.bytes = Arc::clone(shared_bytes);
                self.covers.insert(path, cover);
            }
        }
        if current_touched {
            self.sync_mpris();
        }
        current_touched || self.queue_open
    }

    fn apply_engine_event(&mut self, event: EngineEvent) -> bool {
        match event {
            EngineEvent::Loaded {
                generation,
                duration,
            } => {
                if generation != self.engine.generation() {
                    return false;
                }
                if let (Some(dur), Some(cur)) = (duration, self.queue.current()) {
                    let path = cur.path.clone();
                    self.queue.update_duration_for_path(&path, dur);
                }
                self.sync_mpris();
                true
            }
            EngineEvent::TrackEnded { generation } => {
                if generation != self.engine.generation() {
                    return false;
                }
                self.go_next(true);
                true
            }
            EngineEvent::Error {
                generation,
                message,
            } => {
                if generation != self.engine.generation() {
                    return false;
                }
                self.status = PlaybackStatus::Paused;
                self.update_spectrum_driver();
                let name = self
                    .queue
                    .current()
                    .map_or_else(String::new, |item| item.title.clone());
                self.sender
                    .toast(tr!("toast-cannot-open", name = name, error = message));
                self.sync_mpris();
                true
            }
        }
    }

    fn apply_mpris_command(&mut self, cmd: MprisCommand) -> bool {
        match cmd {
            MprisCommand::Play => self.set_playing(true),
            MprisCommand::Pause => self.set_playing(false),
            MprisCommand::PlayPause => self.toggle_play_pause(),
            MprisCommand::Stop => self.stop_playback(),
            MprisCommand::Next => self.go_next(false),
            MprisCommand::Previous => self.go_previous(),
            MprisCommand::SeekOffsetUs(offset_us) => self.seek_by_micros(offset_us),
            MprisCommand::SetPosition(pos) => self.seek_to(pos),
            MprisCommand::SetVolume(vol) => self.set_volume(vol, true),
            MprisCommand::SetShuffle(enabled) => {
                self.queue.set_shuffle(enabled);
                self.sync_mpris();
                self.persist_state();
            }
            MprisCommand::SetRepeat(mode) => {
                self.queue.set_repeat(mode);
                self.sync_mpris();
                self.persist_state();
            }
            MprisCommand::OpenUri(uri) => {
                if let Some(path) = library::path_of(&uri) {
                    return self.apply(Message::OpenPaths {
                        paths: vec![path],
                        replace: true,
                    });
                }
                return false;
            }
            MprisCommand::Raise => {
                self.sender.raise();
                return false;
            }
            MprisCommand::Quit => {
                self.persist_state_sync();
                self.sender.close();
                return false;
            }
        }
        true
    }

    fn toggle_play_pause(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        self.set_playing(!self.is_playing());
    }

    fn set_playing(&mut self, play: bool) {
        if self.queue.is_empty() {
            return;
        }
        if self.status == PlaybackStatus::Stopped && play {
            self.load_current(Duration::ZERO, true);
            return;
        }
        self.status = if play {
            PlaybackStatus::Playing
        } else {
            PlaybackStatus::Paused
        };
        if play {
            self.engine.play();
        } else {
            self.last_position = self.engine.position();
            self.engine.pause();
            self.persist_state();
        }
        self.update_spectrum_driver();
        self.sync_mpris();
    }

    fn go_next(&mut self, auto_advance: bool) {
        if self.queue.advance_next(auto_advance).is_some() {
            self.load_current(Duration::ZERO, true);
        } else {
            self.status = PlaybackStatus::Stopped;
            self.last_position = Duration::ZERO;
            self.displayed_second = 0;
            self.engine.pause();
            self.update_spectrum_driver();
            self.sync_mpris();
            self.persist_state();
        }
    }

    fn go_previous(&mut self) {
        if self.current_position() > RESTART_THRESHOLD {
            self.seek_to(Duration::ZERO);
            return;
        }
        if self.queue.step_previous().is_some() {
            self.load_current(Duration::ZERO, true);
        } else if self.queue.current().is_some() {
            self.seek_to(Duration::ZERO);
        }
    }

    fn remove_track(&mut self, id: u64) {
        let was_playing = self.is_playing();
        let current_changed = self.queue.remove_id(id);
        self.retain_cached_for_queue();
        if current_changed {
            self.load_current(Duration::ZERO, was_playing);
        } else {
            self.sync_mpris();
            self.persist_state();
        }
    }

    fn move_track_by(&mut self, id: u64, delta: isize) -> bool {
        let Some(pos) = self.queue.items().iter().position(|item| item.id == id) else {
            return false;
        };
        let Some(target) = pos.checked_add_signed(delta) else {
            return false;
        };
        if !self.queue.move_item(pos, target) {
            return false;
        }
        self.sync_mpris();
        self.persist_state();
        true
    }

    fn apply_reorder(&mut self, event: &ReorderEvent<u64>) -> bool {
        let ids: Vec<u64> = self.queue.items().iter().map(|item| item.id).collect();
        if let Some(drop) = self.reorder.update_list(event, &ids)
            && let ReorderTarget::Slot { index, .. } = drop.target
            && self.queue.move_id_to(drop.item, index)
        {
            self.sync_mpris();
            self.persist_state();
        }
        true
    }

    fn set_volume(&mut self, volume: f32, persist: bool) {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.volume = clamped;
        if clamped > 0.001 {
            self.last_nonzero_volume = clamped;
            if self.muted {
                self.muted = false;
                self.engine.set_muted(false);
            }
        }
        self.engine.set_volume(clamped);
        self.sync_mpris();
        if persist {
            self.persist_state();
        }
    }

    fn toggle_mute(&mut self) {
        if !self.muted && self.volume <= 0.001 {
            let restored = self.last_nonzero_volume.clamp(0.1, 1.0);
            self.volume = restored;
            self.engine.set_volume(restored);
            self.engine.set_muted(false);
        } else {
            self.muted = !self.muted;
            if !self.muted && self.volume <= 0.001 {
                let restored = self.last_nonzero_volume.clamp(0.1, 1.0);
                self.volume = restored;
                self.engine.set_volume(restored);
            }
            self.engine.set_muted(self.muted);
        }
        self.sync_mpris();
        self.persist_state();
    }

    fn apply_scrub(&mut self, share: f32, held: bool) {
        if !share.is_finite() {
            return;
        }
        let Some(track) = self.queue.current() else {
            return;
        };
        let duration = self.current_duration(track);
        if duration.is_zero() {
            return;
        }
        let share = share.clamp(0.0, 1.0);
        if held {
            self.scrubbing = Some(share);
        } else {
            self.scrubbing = None;
            let target = duration.mul_f32(share);
            self.seek_to(target);
        }
    }

    fn seek_relative(&mut self, delta_secs: i64) {
        let Some(track) = self.queue.current() else {
            return;
        };
        let duration = self.current_duration(track);
        let current = self.current_position();
        let target = if delta_secs >= 0 {
            let advanced = current.saturating_add(Duration::from_secs(delta_secs.unsigned_abs()));
            if duration.is_zero() {
                advanced
            } else {
                advanced.min(duration)
            }
        } else {
            current.saturating_sub(Duration::from_secs(delta_secs.unsigned_abs()))
        };
        self.seek_to(target);
    }

    fn seek_by_micros(&mut self, offset_us: i64) {
        let Some(track) = self.queue.current() else {
            return;
        };
        let duration = self.current_duration(track);
        let current = self.current_position();
        let target = if offset_us >= 0 {
            let advanced = current.saturating_add(Duration::from_micros(offset_us.unsigned_abs()));
            if duration.is_zero() {
                advanced
            } else {
                advanced.min(duration)
            }
        } else {
            current.saturating_sub(Duration::from_micros(offset_us.unsigned_abs()))
        };
        self.seek_to(target);
    }

    fn seek_to(&mut self, position: Duration) {
        let duration = self
            .queue
            .current()
            .map_or(Duration::ZERO, |track| self.current_duration(track));
        let clamped = if duration.is_zero() {
            position
        } else {
            position.min(duration)
        };
        self.last_position = clamped;
        self.displayed_second = clamped.as_secs();
        self.prev_restart_ready = clamped > RESTART_THRESHOLD;
        self.engine.seek(clamped);
        self.mpris.notify_seeked(clamped);
        self.sync_mpris();
    }

    fn apply_stage_sized(&mut self, width: f32, height: f32) -> bool {
        if width.is_finite() && width > 0.0 {
            self.stage_width = Some(width);
        }
        let page_height = self.window_height.map_or(height, |window_h| {
            (window_h - self.toolbar_height.get()).max(0.0)
        });
        self.update_layout(width, page_height)
    }

    fn apply_window_changed(&mut self, geometry: &WindowGeometry) -> bool {
        let was = self.suspended.replace(geometry.state.suspended);
        if was != geometry.state.suspended {
            self.update_spectrum_driver();
        }
        if !geometry.height.is_finite() || geometry.height <= 0.0 {
            return false;
        }
        self.window_height = Some(geometry.height);
        if geometry.width.is_finite() && geometry.width > 0.0 {
            self.stage_width = Some(if self.queue_open {
                self.stage_width
                    .map_or(geometry.width, |w| w.min(geometry.width))
            } else {
                geometry.width
            });
        }
        let width = self.stage_width.unwrap_or(geometry.width);
        let page_height = (geometry.height - self.toolbar_height.get()).max(0.0);
        self.update_layout(width, page_height)
    }

    fn update_layout(&mut self, width: f32, page_height: f32) -> bool {
        let next_layout = StageLayout::from_page_size(width, page_height);
        if self.layout == Some(next_layout) {
            return false;
        }
        self.layout = Some(next_layout);
        true
    }

    pub(crate) fn resolved_layout(&self, cx: &Context) -> StageLayout {
        let toolbar_h = meridian_toolkit::toolbar_height(cx.style().corner_scale);
        self.toolbar_height.set(toolbar_h);
        let window_size = cx.size();
        let window_h = window_size.map(|(_, h)| h).or(self.window_height);
        let width = match (self.stage_width, window_size) {
            (Some(stage_w), Some((win_w, _))) => stage_w.min(win_w),
            (Some(stage_w), None) => stage_w,
            (None, Some((win_w, _))) => win_w,
            (None, None) => return self.layout.unwrap_or_default(),
        };
        if let Some(height) = window_h {
            let page_height = (height - toolbar_h).max(0.0);
            StageLayout::from_page_size(width, page_height)
        } else {
            StageLayout {
                compact_width: width.is_finite() && width > 0.0 && width <= COMPACT_PAGE_WIDTH_MAX,
                height_tier: self.layout.map_or(HeightTier::Regular, |l| l.height_tier),
            }
        }
    }

    fn page(&self, cx: &Context) -> Page<Message> {
        Page::new(ui::page_content(self, cx))
            .action(
                icon_button("list-add-symbolic", tr!("action-add-files"))
                    .on_press(Message::ChooseFiles { replace: false }),
            )
            .action(
                icon_button("sidebar-show-right-symbolic", tr!("action-toggle-queue"))
                    .active(self.queue_open)
                    .on_press(Message::ToggleQueue),
            )
    }

    fn menu(&self) -> Vec<Vec<MenuItem<Message>>> {
        let open_section = vec![
            MenuItem::new(
                tr!("action-open-files"),
                Message::ChooseFiles { replace: true },
            ),
            MenuItem::new(
                tr!("action-open-folder"),
                Message::ChooseFolder { replace: true },
            ),
            MenuItem::new(
                tr!("action-add-files"),
                Message::ChooseFiles { replace: false },
            ),
            MenuItem::new(
                tr!("action-add-folder"),
                Message::ChooseFolder { replace: false },
            ),
        ];
        if self.queue.is_empty() {
            return vec![open_section];
        }
        let queue_section =
            vec![MenuItem::new(tr!("action-clear-queue"), Message::ClearQueue).destructive()];
        vec![open_section, queue_section]
    }

    fn shortcuts() -> Vec<ShortcutSection> {
        let pair = |label: String, keys: &[&str]| {
            (
                label,
                keys.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>(),
            )
        };
        let playback = vec![
            pair(tr!("shortcut-play-pause"), &["space"]),
            pair(tr!("action-next"), &["<Control>Right"]),
            pair(tr!("action-previous"), &["<Control>Left"]),
            pair(tr!("shortcut-seek-forward"), &["Right"]),
            pair(tr!("shortcut-seek-backward"), &["Left"]),
            pair(tr!("shortcut-volume-up"), &["Up"]),
            pair(tr!("shortcut-volume-down"), &["Down"]),
            pair(tr!("action-mute"), &["m"]),
            pair(tr!("action-shuffle"), &["s"]),
            pair(tr!("shortcut-cycle-repeat"), &["r"]),
        ];
        let queue_keys = vec![
            pair(tr!("action-open-files"), &["<Control>o"]),
            pair(tr!("action-open-folder"), &["<Control><Shift>o"]),
            pair(tr!("shortcut-toggle-queue"), &["F8"]),
            pair(tr!("action-clear-queue"), &["<Control>l"]),
        ];
        vec![
            ShortcutSection {
                title: tr!("shortcut-section-playback"),
                shortcuts: playback,
            },
            ShortcutSection {
                title: tr!("shortcut-section-queue"),
                shortcuts: queue_keys,
            },
        ]
    }
}

impl App for Pulse {
    type Message = Message;

    fn update(&mut self, message: Message) {
        let _ = self.apply(message);
    }

    fn update_changed(&mut self, message: Message) -> bool {
        self.apply(message)
    }

    fn body(&self, cx: &Context) -> Body<Message> {
        let suspended = cx.suspended();
        self.suspended.set(suspended);
        let window_title = self.queue.current().map_or_else(
            || "Pulse".to_owned(),
            |track| tr!("window-title", title = track.title.clone()),
        );
        let lifted = self.reorder.lifted(|id| {
            let total = self.queue.len();
            let current_id = self.queue.current().map(|item| item.id);
            self.queue
                .items()
                .iter()
                .enumerate()
                .find(|(_, item)| item.id == *id)
                .map_or_else(empty, |(idx, item)| {
                    ui::queue_row(item, idx, total, current_id == Some(*id))
                })
        });
        let seek_secs = i64::try_from(SEEK_STEP.as_secs()).unwrap_or(5);

        let queue_label = if self.queue_open {
            tr!("action-hide-queue")
        } else {
            tr!("action-show-queue")
        };
        Body::page(self.page(cx))
            .window_title(window_title)
            .menu(self.menu())
            .shortcuts(Self::shortcuts())
            .info(ui::queue_panel(self))
            .info_label(queue_label)
            .info_width(QUEUE_PANEL_MIN, QUEUE_PANEL_MAX)
            .info_open(self.queue_open, Message::ToggleQueue)
            .over(lifted)
            .on_window_change(Message::WindowChanged)
            .on_close(Message::CloseRequested)
            .shortcut("space", Message::TogglePlayPause)
            .shortcut("Right", Message::SeekBy(seek_secs))
            .shortcut("Left", Message::SeekBy(-seek_secs))
            .shortcut("<Control>Right", Message::Next)
            .shortcut("<Control>Left", Message::Previous)
            .shortcut("Up", Message::AdjustVolume(VOLUME_STEP))
            .shortcut("Down", Message::AdjustVolume(-VOLUME_STEP))
            .shortcut("m", Message::ToggleMute)
            .shortcut("s", Message::ToggleShuffle)
            .shortcut("r", Message::CycleRepeat)
            .shortcut("<Control>o", Message::ChooseFiles { replace: true })
            .shortcut("<Control><Shift>o", Message::ChooseFolder { replace: true })
            .shortcut("<Control>l", Message::ClearQueue)
    }
}

fn default_state_file() -> PathBuf {
    meridian_dirs::state_home().join(ID).join("state.json")
}

fn default_cache_dir() -> PathBuf {
    meridian_dirs::cache_home().join(ID)
}

#[cfg(test)]
mod tests;

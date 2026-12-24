//! Pulse: audio player of the Meridian desktop with a live spectrum over an
//! interactive whole-track waveform seek bar, queue persistence, MPRIS2, and
//! portal global shortcuts.

mod cli;
mod config;
mod decode;
mod engine;
mod global_shortcuts;
mod i18n;
mod layout;
mod library;
mod metadata;
mod mpris;
mod playback;
mod playlist;
mod queue;
mod spectrum;
mod ui;
mod waveform;

use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use meridian_toolkit::{prelude::*, settings::Settings};

use crate::{
    config::{Config, OpenMode},
    engine::{AudioEngine, EngineEvent},
    global_shortcuts::{GlobalShortcutsEvent, GlobalShortcutsService, GlobalShortcutsState},
    metadata::{CoverArt, TrackMeta},
    mpris::{MprisCommand, MprisService, MprisState, PlaybackStatus},
    queue::{PersistedState, Queue, QueueItem, QueueSnapshot, StateSaver},
    spectrum::{SPECTRUM_BARS, SpectrumAnalyzer},
    waveform::Waveform,
};

pub use crate::layout::{DropState, HeightTier, StageLayout};

pub(crate) const ID: &str = "org.hexmoss.Pulse";
pub(crate) const SPECTRUM_TICK: Duration = Duration::from_millis(25);
const SEEK_STEP: Duration = Duration::from_secs(5);
pub(crate) const RESTART_THRESHOLD: Duration = Duration::from_secs(3);
const VOLUME_STEP: f32 = 0.05;
const QUEUE_PANEL_MIN: f32 = 280.0;
const QUEUE_PANEL_MAX: f32 = 380.0;
pub(crate) const META_BATCH_SIZE: usize = 16;

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::builder()
                .with_default_directive(tracing_subscriber::filter::LevelFilter::WARN.into())
                .from_env_lossy(),
        )
        .with_writer(std::io::stderr)
        .init();

    let settings = config::app_settings();
    let initial_config = config::load(&settings);

    let translators = tr!("translator-credits");
    let translators = if translators == "translator-credits" {
        String::new()
    } else {
        translators
    };
    let about = About::default()
        .icon(ID)
        .version(env!("CARGO_PKG_VERSION"))
        .website("https://github.com/hexmoss-dev/pulse")
        .issues("https://github.com/hexmoss-dev/pulse/issues")
        .license("GPL-3.0-or-later")
        .copyright("© sachesi")
        .comments(tr!("about-summary"))
        .translators(translators);

    Program::new(ID)
        .name(tr!("app-title"))
        .size(900, 620)
        .min_size(360, 420)
        .about(about)
        .keep_in_background(initial_config.keep_in_background)
        .on_arguments_in(cli::parse_arguments)
        .run(move |sender| Pulse::new(sender, settings, default_state_file(), default_cache_dir()))
}

#[derive(Clone)]
pub enum Message {
    OpenExternal {
        paths: Vec<PathBuf>,
        mode: Option<OpenMode>,
    },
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
    GlobalShortcuts(GlobalShortcutsEvent),
    ConfigureGlobalShortcuts,
    ConfigureGlobalShortcutsFor(String),
    SetOpenMode(OpenMode),
    SetKeepInBackground(bool),
    ConfigChanged(Config),
    TogglePlayPause,
    Play,
    Pause,
    Stop,
    ToggleStopAfterCurrent,
    SetStopAfterCurrent(bool),
    Next,
    Previous,
    SelectTrack(u64),
    RemoveTrack(u64),
    RemoveTracks(Vec<u64>),
    RemoveSelectedTracks,
    MoveTrack(u64, isize),
    MoveSelectedTracks(isize),
    QueueReorder(ReorderEvent<u64>),
    SetSelection(Vec<u64>),
    ToggleTrackSelected(u64),
    SelectTrackRange(u64),
    SelectAllTracks,
    ClearSelection,
    ClearQueue,
    Undo,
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
    SetPlaylistVisible(bool),
    TogglePlaylistDetached,
    SetPlaylistDetached(bool),
    SetExpandedHeight(u32),
    StageSized(f32, f32),
    WindowChanged(WindowGeometry),
    SpectrumTick,
    CloseRequested,
    #[cfg(test)]
    TestPlaced(&'static str, Placed),
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "top-level application state holds independent playback and playlist toggles"
)]
pub struct Pulse {
    pub(crate) sender: Sender<Message>,
    pub(crate) settings: Settings,
    pub(crate) config: Config,
    pub(crate) engine: AudioEngine,
    pub(crate) mpris: MprisService,
    global_shortcuts: GlobalShortcutsService,
    pub(crate) global_shortcuts_state: GlobalShortcutsState,
    state_file: PathBuf,
    state_saver: StateSaver,
    pub(crate) cache_dir: PathBuf,
    pub(crate) queue: Queue,
    pub(crate) undo_stack: VecDeque<QueueSnapshot>,
    pub(crate) selected_ids: Vec<u64>,
    pub(crate) selection_anchor: Option<u64>,
    pub(crate) stop_after_current: bool,
    pub(crate) spectrum_handle: LevelsHandle,
    pub(crate) spectrum: SpectrumAnalyzer,
    pub(crate) spectrum_timer: Option<Timer>,
    pub(crate) pcm_scratch: Vec<f32>,
    pub(crate) covers: HashMap<PathBuf, CoverArt>,
    pub(crate) cover_blobs: HashMap<u64, Arc<[u8]>>,
    pub(crate) waveforms: HashMap<PathBuf, Waveform>,
    pub(crate) waveform_segments: HashMap<PathBuf, Vec<Segment>>,
    placeholder_segments: Vec<Segment>,
    pub(crate) waveform_task: Option<Task>,
    pub(crate) waveform_cancel: Arc<AtomicBool>,
    pub(crate) meta_cancel: Arc<AtomicBool>,
    pub(crate) open_generation: u64,
    pub(crate) choosing: Option<Task>,
    pub(crate) reorder: Reorder<u64>,
    pub(crate) playlist_visible: bool,
    pub(crate) playlist_detached: bool,
    pub(crate) expanded_height: Option<u32>,
    pub(crate) volume: f32,
    pub(crate) last_nonzero_volume: f32,
    pub(crate) muted: bool,
    pub(crate) drop_state: DropState,
    pub(crate) layout: Option<StageLayout>,
    pub(crate) stage_width: Option<f32>,
    pub(crate) window_height: Option<f32>,
    pub(crate) toolbar_height: Cell<f32>,
    pub(crate) status: PlaybackStatus,
    pub(crate) scrubbing: Option<f32>,
    pub(crate) displayed_second: u64,
    pub(crate) prev_restart_ready: bool,
    pub(crate) last_position: Duration,
    pub(crate) suspended: Cell<bool>,
    #[cfg(test)]
    pub(crate) test_places: HashMap<&'static str, Placed>,
}

impl Pulse {
    fn new(
        sender: Sender<Message>,
        settings: Settings,
        state_file: PathBuf,
        cache_dir: PathBuf,
    ) -> Self {
        let engine_sender = sender.remote();
        let engine = AudioEngine::start(move |event| {
            let _ = engine_sender.send(Message::Engine(event));
        });
        let mpris_sender = sender.remote();
        let mpris = MprisService::start(move |cmd| {
            let _ = mpris_sender.send(Message::Mpris(cmd));
        });
        let shortcuts_sender = sender.remote();
        let global_shortcuts = GlobalShortcutsService::start(move |event| {
            let _ = shortcuts_sender.send(Message::GlobalShortcuts(event));
        });
        let state_saver = StateSaver::background(state_file.clone());
        Self::with_backends(
            sender,
            settings,
            engine,
            mpris,
            global_shortcuts,
            state_file,
            state_saver,
            cache_dir,
        )
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(
        sender: Sender<Message>,
        state_file: PathBuf,
        cache_dir: PathBuf,
    ) -> Self {
        let settings_root = state_file
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("settings");
        Self::new_for_test_with_settings(
            sender,
            Settings::in_folder(&settings_root),
            state_file,
            cache_dir,
        )
    }

    #[cfg(test)]
    pub(crate) fn new_for_test_with_settings(
        sender: Sender<Message>,
        settings: Settings,
        state_file: PathBuf,
        cache_dir: PathBuf,
    ) -> Self {
        let state_saver = StateSaver::inline(state_file.clone());
        Self::with_backends(
            sender,
            settings,
            AudioEngine::headless(),
            MprisService::disabled(),
            GlobalShortcutsService::disabled(),
            state_file,
            state_saver,
            cache_dir,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal constructor wires independent runtime backends for live and test modes"
    )]
    fn with_backends(
        sender: Sender<Message>,
        settings: Settings,
        engine: AudioEngine,
        mpris: MprisService,
        global_shortcuts: GlobalShortcutsService,
        state_file: PathBuf,
        state_saver: StateSaver,
        cache_dir: PathBuf,
    ) -> Self {
        let initial_config = config::load(&settings);
        sender.set_keep_in_background(initial_config.keep_in_background);
        let mut pulse = Self {
            sender,
            settings,
            config: initial_config,
            engine,
            mpris,
            global_shortcuts,
            global_shortcuts_state: GlobalShortcutsState::default(),
            state_file,
            state_saver,
            cache_dir,
            queue: Queue::new(),
            undo_stack: VecDeque::new(),
            selected_ids: Vec::new(),
            selection_anchor: None,
            stop_after_current: false,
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
            playlist_visible: false,
            playlist_detached: false,
            expanded_height: None,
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

    #[expect(dead_code, reason = "used by deck UI transport controls")]
    pub(crate) fn playback_status(&self) -> PlaybackStatus {
        self.status
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[expect(dead_code, reason = "used by playlist multi-select view")]
    pub(crate) fn is_selected(&self, id: u64) -> bool {
        self.selected_ids.contains(&id)
    }

    #[expect(dead_code, reason = "used by playlist multi-select view")]
    pub(crate) fn selected_ids(&self) -> &[u64] {
        &self.selected_ids
    }

    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used by preferences global shortcuts section")
    )]
    pub(crate) fn can_configure_global_shortcuts(&self) -> bool {
        self.global_shortcuts_state.can_configure_shortcuts
    }

    pub(crate) fn configure_global_shortcuts(&self, parent_window: impl Into<String>) {
        self.global_shortcuts.configure(parent_window.into());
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
        self.current_position()
    }

    pub(crate) fn can_step_previous(&self) -> bool {
        self.queue.can_go_previous() || self.current_position() > RESTART_THRESHOLD
    }

    pub(crate) fn current_position(&self) -> Duration {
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
        self.playlist_visible = saved.playlist_visible;
        self.playlist_detached = saved.playlist_detached;
        self.expanded_height = saved.expanded_height.filter(|&height| height > 0);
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

    pub(crate) fn sync_mpris(&self) {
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

    pub(crate) fn apply(&mut self, message: Message) -> bool {
        match message {
            Message::SpectrumTick => return self.step_spectrum(),
            Message::OpenExternal { paths, mode } => {
                let replace = mode.unwrap_or(self.config.open_mode).replaces();
                self.open_paths(paths, replace);
                return false;
            }
            Message::OpenPaths { paths, replace } => {
                self.open_paths(paths, replace);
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
                        self.open_paths(paths, replace);
                        return false;
                    }
                    Ok(_) => return false,
                    Err(error) => {
                        self.sender.toast(tr!("toast-cannot-choose", error = error));
                    }
                }
            }
            Message::MetaBatch(batch) => return self.apply_meta_batch(batch),
            Message::WaveformReady { path, waveform } => {
                return self.apply_waveform_ready(path, waveform);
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
                    let replace = self.config.open_mode.replaces();
                    self.open_paths(paths, replace);
                }
                return had_hover;
            }
            Message::Engine(event) => return self.apply_engine_event(event),
            Message::Mpris(cmd) => return self.apply_mpris_command(cmd),
            Message::GlobalShortcuts(event) => return self.apply_global_shortcuts_event(event),
            Message::ConfigureGlobalShortcuts => {
                self.configure_global_shortcuts(String::new());
                return false;
            }
            Message::ConfigureGlobalShortcutsFor(parent) => {
                self.configure_global_shortcuts(parent);
                return false;
            }
            Message::SetOpenMode(mode) => return self.set_open_mode(mode),
            Message::SetKeepInBackground(keep) => return self.set_keep_in_background(keep),
            Message::ConfigChanged(next) => return self.apply_config_changed(next),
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
            Message::ToggleStopAfterCurrent => {
                self.stop_after_current = !self.stop_after_current;
            }
            Message::SetStopAfterCurrent(armed) => {
                if self.stop_after_current == armed {
                    return false;
                }
                self.stop_after_current = armed;
            }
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
            Message::RemoveTrack(id) => return self.remove_tracks(&[id]),
            Message::RemoveTracks(ids) => return self.remove_tracks(&ids),
            Message::RemoveSelectedTracks => {
                let ids = self.selected_ids.clone();
                return self.remove_tracks(&ids);
            }
            Message::MoveTrack(id, delta) => return self.move_track_by(id, delta),
            Message::MoveSelectedTracks(delta) => return self.move_selected_tracks(delta),
            Message::QueueReorder(event) => return self.apply_reorder(&event),
            Message::SetSelection(ids) => return self.set_selection(ids),
            Message::ToggleTrackSelected(id) => return self.toggle_track_selected(id),
            Message::SelectTrackRange(id) => return self.select_track_range(id),
            Message::SelectAllTracks => return self.select_all_tracks(),
            Message::ClearSelection => return self.clear_selection(),
            Message::ClearQueue => return self.clear_queue(),
            Message::Undo => return self.undo_queue(),
            other => return self.apply_window_message(other),
        }
        true
    }

    fn apply_window_message(&mut self, message: Message) -> bool {
        match message {
            Message::ToggleQueue => {
                self.playlist_visible = !self.playlist_visible;
                self.persist_state();
            }
            Message::SetPlaylistVisible(visible) => {
                if self.playlist_visible == visible {
                    return false;
                }
                self.playlist_visible = visible;
                self.persist_state();
            }
            Message::TogglePlaylistDetached => {
                self.playlist_detached = !self.playlist_detached;
                self.persist_state();
            }
            Message::SetPlaylistDetached(detached) => {
                if self.playlist_detached == detached {
                    return false;
                }
                self.playlist_detached = detached;
                self.persist_state();
            }
            Message::SetExpandedHeight(height) => {
                let next = (height > 0).then_some(height);
                if self.expanded_height == next {
                    return false;
                }
                self.expanded_height = next;
                self.persist_state();
            }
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

    fn page(&self, cx: &Context) -> Page<Message> {
        Page::new(ui::page_content(self, cx)).action(
            icon_button("list-add-symbolic", tr!("action-add-files"))
                .on_press(Message::ChooseFiles { replace: false }),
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
        if self.queue.is_empty() && !self.can_undo() {
            return vec![open_section];
        }
        let mut queue_section = Vec::new();
        if self.can_undo() {
            queue_section.push(MenuItem::new(tr!("action-undo"), Message::Undo));
        }
        if !self.queue.is_empty() {
            queue_section
                .push(MenuItem::new(tr!("action-clear-queue"), Message::ClearQueue).destructive());
        }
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
            pair(tr!("action-stop-after-current"), &["<Control><Shift>s"]),
        ];
        let queue_keys = vec![
            pair(tr!("action-open-files"), &["<Control>o"]),
            pair(tr!("action-open-folder"), &["<Control><Shift>o"]),
            pair(tr!("shortcut-toggle-queue"), &["F8"]),
            pair(tr!("action-clear-queue"), &["<Control>l"]),
            pair(tr!("action-undo"), &["<Control>z"]),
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

    fn subscriptions(&self, _cx: &Context) -> Vec<Subscription<Message>> {
        vec![
            self.settings
                .followed::<Config>()
                .map(Message::ConfigChanged),
        ]
    }

    fn body(&self, cx: &Context) -> Body<Message> {
        let suspended = cx.suspended();
        self.suspended.set(suspended);
        let window_title = self.queue.current().map_or_else(
            || tr!("app-title"),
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

        let queue_label = if self.playlist_visible {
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
            .info_open(self.playlist_visible, Message::ToggleQueue)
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
            .shortcut("<Control><Shift>s", Message::ToggleStopAfterCurrent)
            .shortcut("<Control>o", Message::ChooseFiles { replace: true })
            .shortcut("<Control><Shift>o", Message::ChooseFolder { replace: true })
            .shortcut("<Control>l", Message::ClearQueue)
            .shortcut("<Control>z", Message::Undo)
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

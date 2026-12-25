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
mod view;
mod waveform;

#[cfg(test)]
use std::rc::Rc;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use meridian_toolkit::{PortalError, prelude::*, settings::Settings};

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

pub use crate::layout::DropState;

pub(crate) const ID: &str = "org.hexmoss.Pulse";
pub(crate) const SPECTRUM_TICK: Duration = Duration::from_millis(25);
pub(crate) const SEEK_SECONDS: i64 = 5;
pub(crate) const RESTART_THRESHOLD: Duration = Duration::from_secs(3);
pub(crate) const VOLUME_STEP: f32 = 0.05;
/// Fixed width of the main window, and its fixed height while the playlist is docked.
pub(crate) const DEFAULT_WINDOW_SIZE: (u32, u32) = (360, 720);
/// Narrowest window width: the transport row and the stacked volume slider fit.
pub(crate) const MIN_WINDOW_WIDTH: u32 = 360;
pub(crate) const META_BATCH_SIZE: usize = 16;
/// Larger batch size once the first visible screenful of tracks has metadata.
pub(crate) const META_BULK_BATCH_SIZE: usize = 64;

fn main() -> ExitCode {
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(output) = cli::early_exit(&cli_args) {
        print!("{output}");
        return ExitCode::SUCCESS;
    }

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
    let state_file = default_state_file();
    let initial_state = queue::load_state(&state_file);
    // A docked playlist opens at the fixed docked height; the deck alone opens
    // at the height it takes.
    let initial_height = if initial_state
        .as_ref()
        .is_some_and(|saved| saved.playlist_visible && !saved.playlist_detached)
    {
        DEFAULT_WINDOW_SIZE.1
    } else {
        0
    };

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
        .size(DEFAULT_WINDOW_SIZE.0, initial_height)
        .min_size(MIN_WINDOW_WIDTH, initial_height)
        .max_size(DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
        .about(about)
        .keep_in_background(initial_config.keep_in_background)
        .on_arguments_in(cli::parse_arguments)
        .run(move |sender| {
            Pulse::new(
                sender,
                settings,
                state_file,
                initial_state,
                default_cache_dir(),
            )
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenOrigin {
    External,
    MainWindow,
    PlaylistWindow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PendingConfirm {
    ClearQueue,
    RemoveTracks(Vec<u64>),
    ReplaceQueue(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UndoToastKind {
    Cleared,
    Replaced,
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
        origin: OpenOrigin,
    },
    PruneUnavailableRestored {
        generation: u64,
        missing_ids: Vec<u64>,
    },
    ChooseFiles {
        replace: bool,
    },
    ChooseFolder {
        replace: bool,
    },
    Chosen {
        replace: bool,
        result: Result<Vec<PathBuf>, PortalError>,
    },
    MetaBatch(Vec<(u64, PathBuf, TrackMeta)>),
    WaveformReady {
        path: PathBuf,
        waveform: Option<Waveform>,
    },
    DropHover(DropState),
    DropFiles {
        paths: Vec<PathBuf>,
        from_playlist: bool,
    },
    Engine(EngineEvent),
    Mpris(MprisCommand),
    GlobalShortcuts(GlobalShortcutsEvent),
    ConfigureGlobalShortcuts,
    SetOpenMode(OpenMode),
    SetKeepInBackground(bool),
    ConfigChanged(Config),
    TogglePlayPause,
    Play,
    Pause,
    Stop,
    ToggleStopAfterCurrent,
    Next,
    Previous,
    SelectTrack(u64),
    SelectAdjacent(isize),
    PlaySelected,
    ToggleSelecting,
    SetSelecting(bool),
    RemoveTrack(u64),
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
    ConfirmPending,
    DismissConfirm,
    DismissUndoToast,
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
    TogglePlaylist,
    SetPlaylistVisible(bool),
    TogglePlaylistDetached,
    SetPlaylistDetached(bool),
    DetachCarried,
    AttachDropped,
    SetExpandedHeight(u32),
    DeckSized(f32),
    WindowChanged(WindowGeometry),
    SetPreferencesOpen(bool),
    SpectrumTick,
    CloseRequested,
    Quit,
    #[cfg(test)]
    TestPlaced(&'static str, Placed),
    #[cfg(test)]
    TestRowPlaced(u64, Placed),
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
    state_saver: StateSaver,
    pub(crate) cache_dir: PathBuf,
    pub(crate) queue: Queue,
    pub(crate) undo_stack: VecDeque<QueueSnapshot>,
    pub(crate) selected_ids: Vec<u64>,
    pub(crate) selected_set: HashSet<u64>,
    pub(crate) selection_rev: u64,
    pub(crate) selection_anchor: Option<u64>,
    pub(crate) selecting: bool,
    pub(crate) track_list_cache: RefCell<Option<ui::TrackListCache>>,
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
    pub(crate) undo_toast: Option<(u64, UndoToastKind)>,
    pub(crate) undo_toast_gen: u64,
    pub(crate) pending_confirm: Option<PendingConfirm>,
    pub(crate) confirm_in_playlist_window: bool,
    pub(crate) preferences_open: bool,
    pub(crate) quitting: bool,
    pub(crate) volume: f32,
    pub(crate) last_nonzero_volume: f32,
    pub(crate) muted: bool,
    pub(crate) drop_state: DropState,
    pub(crate) window_size: Option<(f32, f32)>,
    pub(crate) window_constrained: bool,
    pub(crate) deck_height: Option<f32>,
    pub(crate) toolbar_height: Cell<f32>,
    pub(crate) status: PlaybackStatus,
    pub(crate) scrubbing: Option<f32>,
    pub(crate) displayed_second: u64,
    pub(crate) prev_restart_ready: bool,
    pub(crate) last_position: Duration,
    pub(crate) suspended: bool,
    #[cfg(test)]
    pub(crate) test_places: HashMap<&'static str, Placed>,
    #[cfg(test)]
    pub(crate) test_row_places: RefCell<HashMap<u64, Placed>>,
    #[cfg(test)]
    pub(crate) test_rows_built: Rc<Cell<usize>>,
    #[cfg(test)]
    pub(crate) test_resize_count: Cell<usize>,
}

impl Pulse {
    fn new(
        sender: Sender<Message>,
        settings: Settings,
        state_file: PathBuf,
        initial_state: Option<PersistedState>,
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
        let state_saver = StateSaver::background(state_file);
        Self::with_backends(
            sender,
            settings,
            engine,
            mpris,
            global_shortcuts,
            state_saver,
            initial_state,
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
        let initial_state = queue::load_state(&state_file);
        let state_saver = StateSaver::inline(state_file);
        Self::with_backends(
            sender,
            settings,
            AudioEngine::headless(),
            MprisService::disabled(),
            GlobalShortcutsService::disabled(),
            state_saver,
            initial_state,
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
        state_saver: StateSaver,
        initial_state: Option<PersistedState>,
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
            state_saver,
            cache_dir,
            queue: Queue::new(),
            undo_stack: VecDeque::new(),
            selected_ids: Vec::new(),
            selected_set: HashSet::new(),
            selection_rev: 0,
            selection_anchor: None,
            selecting: false,
            track_list_cache: RefCell::new(None),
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
            undo_toast: None,
            undo_toast_gen: 0,
            pending_confirm: None,
            confirm_in_playlist_window: false,
            preferences_open: false,
            quitting: false,
            volume: 1.0,
            last_nonzero_volume: 1.0,
            muted: false,
            drop_state: DropState::Idle,
            window_size: None,
            window_constrained: false,
            deck_height: None,
            toolbar_height: Cell::new(meridian_toolkit::toolbar_height(1.0)),
            status: PlaybackStatus::Stopped,
            scrubbing: None,
            displayed_second: 0,
            prev_restart_ready: false,
            last_position: Duration::ZERO,
            suspended: false,
            #[cfg(test)]
            test_places: HashMap::new(),
            #[cfg(test)]
            test_row_places: RefCell::new(HashMap::new()),
            #[cfg(test)]
            test_rows_built: Rc::new(Cell::new(0)),
            #[cfg(test)]
            test_resize_count: Cell::new(0),
        };
        pulse.restore_persisted(initial_state);
        pulse
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.status == PlaybackStatus::Playing
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub(crate) fn is_selected(&self, id: u64) -> bool {
        self.selected_set.contains(&id)
    }

    pub(crate) fn selected_ids(&self) -> &[u64] {
        &self.selected_ids
    }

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

    fn restore_persisted(&mut self, saved: Option<PersistedState>) {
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
                self.open_paths(paths, replace, OpenOrigin::External);
                return false;
            }
            Message::OpenPaths { paths, replace } => {
                self.open_paths(paths, replace, OpenOrigin::External);
                return false;
            }
            Message::CollectedPaths {
                generation,
                paths,
                replace,
                origin,
            } => {
                if generation != self.open_generation {
                    return false;
                }
                self.add_collected(paths, replace, origin);
            }
            Message::PruneUnavailableRestored {
                generation,
                missing_ids,
            } => return self.prune_unavailable_restored(generation, &missing_ids),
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
                        self.open_paths(paths, replace, OpenOrigin::MainWindow);
                        return false;
                    }
                    Ok(_) => return false,
                    Err(error) => {
                        self.undo_toast = None;
                        self.sender
                            .toast(tr!("toast-cannot-choose", error = error.to_string()));
                    }
                }
            }
            Message::MetaBatch(batch) => return self.apply_meta_batch(batch),
            Message::WaveformReady { path, waveform } => {
                return self.apply_waveform_ready(path, waveform);
            }
            Message::DropHover(next) => {
                if self.drop_state == next {
                    return false;
                }
                self.drop_state = next;
            }
            Message::DropFiles {
                paths,
                from_playlist,
            } => {
                let had_hover = self.drop_state != DropState::Idle;
                self.drop_state = DropState::Idle;
                if !paths.is_empty() {
                    let replace = self.config.open_mode.replaces();
                    let origin = if from_playlist {
                        OpenOrigin::PlaylistWindow
                    } else {
                        OpenOrigin::MainWindow
                    };
                    self.open_paths(paths, replace, origin);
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
                if self.queue.is_empty() {
                    return false;
                }
                self.stop_after_current = !self.stop_after_current;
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
            Message::SelectAdjacent(delta) => return self.select_adjacent(delta),
            Message::PlaySelected => return self.play_selected(),
            Message::ToggleSelecting => return self.set_selecting(!self.selecting),
            Message::SetSelecting(selecting) => return self.set_selecting(selecting),
            Message::RemoveTrack(id) => return self.remove_tracks(&[id]),
            Message::RemoveSelectedTracks => return self.request_remove_selected_tracks(),
            Message::MoveTrack(id, delta) => return self.move_track_by(id, delta),
            Message::MoveSelectedTracks(delta) => return self.move_selected_tracks(delta),
            Message::QueueReorder(event) => return self.apply_reorder(&event),
            Message::SetSelection(ids) => return self.set_selection(ids),
            Message::ToggleTrackSelected(id) => return self.toggle_track_selected(id),
            Message::SelectTrackRange(id) => return self.select_track_range(id),
            Message::SelectAllTracks => return self.select_all_tracks(),
            Message::ClearSelection => return self.clear_selection(),
            Message::ClearQueue => return self.request_clear_queue(),
            Message::ConfirmPending => return self.confirm_pending(),
            Message::DismissConfirm => return self.dismiss_confirm(),
            Message::DismissUndoToast => return self.undo_toast.take().is_some(),
            Message::Undo => return self.undo_queue(),
            other => return self.apply_window_message(other),
        }
        true
    }

    fn apply_window_message(&mut self, message: Message) -> bool {
        match message {
            Message::TogglePlaylist => {
                self.set_playlist_mode(!self.playlist_visible, self.playlist_detached)
            }
            Message::SetPlaylistVisible(visible) => {
                self.set_playlist_mode(visible, self.playlist_detached)
            }
            Message::TogglePlaylistDetached => {
                self.set_playlist_mode(true, !self.playlist_detached)
            }
            Message::SetPlaylistDetached(detached) => self.set_playlist_mode(true, detached),
            Message::DetachCarried => {
                self.set_playlist_mode(true, true);
                self.sender.carry_window(view::PLAYLIST_WINDOW);
                true
            }
            Message::AttachDropped => {
                self.drop_state = DropState::Idle;
                self.set_playlist_mode(true, false);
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
            Message::SetPreferencesOpen(open) => {
                let changed = self.preferences_open != open;
                self.preferences_open = open;
                changed
            }
            Message::CloseRequested | Message::Quit => {
                self.quit();
                false
            }
            #[cfg(test)]
            Message::TestPlaced(name, placed) => {
                self.test_places.insert(name, placed);
                false
            }
            #[cfg(test)]
            Message::TestRowPlaced(id, placed) => {
                self.test_row_places.borrow_mut().insert(id, placed);
                false
            }
            _ => false,
        }
    }

    /// Saves the queue at once, then closes both windows and ends the program.
    pub(crate) fn quit(&mut self) {
        self.persist_state_sync();
        self.quitting = true;
        self.sender.close();
        self.sender.quit();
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

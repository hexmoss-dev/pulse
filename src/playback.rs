//! Playback lifecycle, stop-after-current transitions, background media tasks,
//! and external control event dispatch.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use meridian_toolkit::files;

use crate::{
    MAX_COVER_BLOB_BYTES, MAX_COVER_BLOBS, META_BATCH_SIZE, META_BULK_BATCH_SIZE, Message,
    OpenOrigin, Pulse, RESTART_THRESHOLD, SHORTCUT_REPEAT_DELAY, SHORTCUT_SEEK_REPEAT,
    SHORTCUT_SEEK_SHARE, SHORTCUT_VOLUME_REPEAT, SPECTRUM_TICK, STANDALONE_POSITION_TICK,
    StoredCover, VOLUME_STEP,
    config::{self, Config, OpenMode},
    engine::EngineEvent,
    global_shortcuts::{
        GlobalShortcutsEvent, GlobalShortcutsState, GlobalShortcutsStatus, ShortcutAction,
    },
    library,
    metadata::{self, TrackMeta},
    mpris::{MprisCommand, PlaybackStatus},
    tr, ui, waveform,
};

impl Pulse {
    pub(crate) fn open_paths(&mut self, paths: Vec<PathBuf>, replace: bool, origin: OpenOrigin) {
        if replace {
            self.open_generation = self.open_generation.wrapping_add(1);
        }
        let generation = self.open_generation;
        self.sender
            .spawn_blocking(move || Message::CollectedPaths {
                generation,
                paths: library::collect_audio_paths(&paths),
                replace,
                origin,
            })
            .detach();
    }

    pub(crate) fn open_chooser(&mut self, folder: bool, replace: bool) {
        let asked = if folder {
            files::Asked::new(tr!("dialog-open-folder")).folder(true)
        } else {
            files::Asked::new(tr!("dialog-open-files"))
                .multiple(true)
                .filter(tr!("filter-audio"), ["audio/*"])
        };
        self.choosing = Some(self.sender.spawn(async move {
            let result = files::open(asked).await;
            Message::Chosen { replace, result }
        }));
    }

    pub(crate) fn load_current(&mut self, start_position: Duration, autoplay: bool) {
        self.load_current_with_persist(start_position, autoplay, true);
    }

    pub(crate) fn load_current_with_persist(
        &mut self,
        start_position: Duration,
        autoplay: bool,
        persist: bool,
    ) {
        let Some(track) = self.queue.current().cloned() else {
            self.stop_playback();
            return;
        };
        self.scrubbing = None;
        self.last_position = start_position;
        self.displayed_second = start_position.as_secs();
        self.prev_restart_ready = self.queue.len() > 1 && start_position > RESTART_THRESHOLD;
        self.status = if autoplay {
            PlaybackStatus::Playing
        } else {
            PlaybackStatus::Paused
        };
        self.engine
            .load(track.path.clone(), start_position, autoplay);
        if let Some(entry) = self.covers.get(&track.path) {
            let hash = entry.content_hash;
            if self.cover_blobs.contains_key(&hash) {
                self.touch_cover_blob_order(hash);
            } else {
                self.spawn_meta_batch(vec![(track.id, track.path.clone())], Some(track.id));
            }
        }
        self.ensure_waveform(track.path);
        self.update_spectrum_driver();
        self.sync_mpris();
        if persist {
            self.persist_state();
        }
    }

    /// Stops playback cleanly and disarms `stop_after_current` so manual Stop,
    /// Clear Queue, `TrackEnded` while armed, and empty-queue transitions all
    /// leave stop-after-current disarmed.
    pub(crate) fn stop_playback(&mut self) {
        self.stop_after_current = false;
        if matches!(
            self.shortcut_repeat.active(),
            Some(ShortcutAction::SeekForward | ShortcutAction::SeekBackward)
        ) {
            let _ = self.shortcut_repeat.take();
        }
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

    pub(crate) fn cancel_meta_reads(&mut self) {
        self.meta_cancel.store(true, Ordering::Release);
        self.meta_cancel = Arc::new(AtomicBool::new(false));
    }

    pub(crate) fn cancel_waveform_task(&mut self) {
        self.waveform_cancel.store(true, Ordering::Release);
        self.waveform_cancel = Arc::new(AtomicBool::new(false));
        self.waveform_task = None;
    }

    pub(crate) fn spawn_meta_batch(
        &self,
        mut items: Vec<(u64, PathBuf)>,
        priority_id: Option<u64>,
    ) {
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
            let mut seen_covers = metadata::CoverDedupCache::new();
            let mut iter = items.into_iter();
            if let Some((id, path)) = iter.next() {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let meta = metadata::read_track_meta_dedup(&path, Some(&cache), &mut seen_covers);
                if !remote.send(Message::MetaBatch(vec![(id, path, meta)])) {
                    return;
                }
            }
            let mut batch_limit = META_BATCH_SIZE;
            let mut chunk = Vec::with_capacity(batch_limit);
            for (id, path) in iter {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let meta = metadata::read_track_meta_dedup(&path, Some(&cache), &mut seen_covers);
                chunk.push((id, path, meta));
                if chunk.len() >= batch_limit {
                    batch_limit = META_BULK_BATCH_SIZE;
                    let batch = std::mem::replace(&mut chunk, Vec::with_capacity(batch_limit));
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

    pub(crate) fn ensure_waveform(&mut self, path: PathBuf) {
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

    pub(crate) fn retain_cached_for_queue(&mut self) {
        let queued: HashSet<&std::path::Path> = self
            .queue
            .items()
            .iter()
            .map(|item| item.path.as_path())
            .collect();
        self.covers
            .retain(|path, _| queued.contains(path.as_path()));
        let active_hashes: HashSet<u64> = self
            .covers
            .values()
            .map(|cover| cover.content_hash)
            .collect();
        self.cover_blobs
            .retain(|hash, _| active_hashes.contains(hash));
        self.cover_blob_order
            .retain(|hash| self.cover_blobs.contains_key(hash));
        self.cover_blob_bytes = self.cover_blobs.values().map(|bytes| bytes.len()).sum();
        self.waveforms
            .retain(|path, _| queued.contains(path.as_path()));
        self.waveform_segments
            .retain(|path, _| queued.contains(path.as_path()));
    }

    fn current_cover_hash(&self) -> Option<u64> {
        let path = &self.queue.current()?.path;
        self.covers.get(path).map(|cover| cover.content_hash)
    }

    fn touch_cover_blob_order(&mut self, hash: u64) {
        if let Some(pos) = self.cover_blob_order.iter().position(|&item| item == hash) {
            self.cover_blob_order.remove(pos);
        }
        self.cover_blob_order.push_back(hash);
    }

    fn store_cover_blob(&mut self, hash: u64, bytes: Arc<[u8]>, pinned: Option<u64>) {
        if self.cover_blobs.contains_key(&hash) {
            self.touch_cover_blob_order(hash);
            return;
        }
        let size = bytes.len();
        self.cover_blobs.insert(hash, bytes);
        self.cover_blob_bytes = self.cover_blob_bytes.saturating_add(size);
        self.cover_blob_order.push_back(hash);
        self.evict_cover_blobs(pinned);
    }

    fn evict_cover_blobs(&mut self, pinned: Option<u64>) {
        while (self.cover_blobs.len() > MAX_COVER_BLOBS
            || self.cover_blob_bytes > MAX_COVER_BLOB_BYTES)
            && self.cover_blobs.len() > 1
        {
            let Some(pos) = self
                .cover_blob_order
                .iter()
                .position(|&hash| Some(hash) != pinned)
            else {
                break;
            };
            if let Some(evicted_hash) = self.cover_blob_order.remove(pos)
                && let Some(removed) = self.cover_blobs.remove(&evicted_hash)
            {
                self.cover_blob_bytes = self.cover_blob_bytes.saturating_sub(removed.len());
            }
        }
    }

    fn needs_spectrum(&self) -> bool {
        self.main_window_shown() && !self.suspended
    }

    fn needs_position_tick(&self) -> bool {
        self.playlist_standalone() && !self.playlist_suspended && self.is_playing()
    }

    pub(crate) fn update_spectrum_driver(&mut self) {
        if self.needs_spectrum() {
            if self.is_playing() || self.spectrum.bars().iter().any(|&v| v > 0.0) {
                self.schedule_spectrum_tick(SPECTRUM_TICK);
            } else {
                self.spectrum_timer = None;
                self.clear_spectrum_bars();
            }
            return;
        }
        self.spectrum.reset();
        self.clear_spectrum_bars();
        if self.needs_position_tick() {
            self.schedule_spectrum_tick(STANDALONE_POSITION_TICK);
        } else {
            self.spectrum_timer = None;
        }
    }

    pub(crate) fn park_spectrum_immediately(&mut self) {
        self.spectrum_timer = None;
        self.spectrum.reset();
        self.clear_spectrum_bars();
    }

    fn schedule_spectrum_tick(&mut self, delay: Duration) {
        self.spectrum_timer = Some(self.sender.after(delay, Message::SpectrumTick));
    }

    fn sync_playback_position(&mut self) -> bool {
        let pos = self.engine.position();
        self.last_position = pos;
        self.mpris.set_position(pos);
        let restart_ready = self.queue.len() > 1 && pos > RESTART_THRESHOLD;
        if restart_ready != self.prev_restart_ready {
            self.prev_restart_ready = restart_ready;
            self.sync_mpris();
        }
        let secs = pos.as_secs();
        if secs != self.displayed_second {
            self.displayed_second = secs;
            return true;
        }
        false
    }

    fn publish_spectrum_bars(&mut self, bars: &[f32; crate::spectrum::SPECTRUM_BARS]) {
        if bars
            .iter()
            .zip(self.last_published_bars.iter())
            .all(|(a, b)| a.to_bits() == b.to_bits())
        {
            return;
        }
        self.last_published_bars = *bars;
        self.spectrum_handle.set(bars);
        #[cfg(test)]
        self.test_spectrum_publishes
            .set(self.test_spectrum_publishes.get() + 1);
    }

    fn clear_spectrum_bars(&mut self) {
        if self.last_published_bars.iter().all(|&v| v.to_bits() == 0) {
            return;
        }
        self.last_published_bars = [0.0; crate::spectrum::SPECTRUM_BARS];
        self.spectrum_handle.clear();
    }

    pub(crate) fn step_spectrum(&mut self) -> bool {
        if self.needs_spectrum() {
            if self.is_playing() {
                self.engine.copy_recent_pcm(&mut self.pcm_scratch);
                let rate = self.engine.sample_rate();
                let bars = *self.spectrum.analyze(&self.pcm_scratch, rate);
                self.publish_spectrum_bars(&bars);
                self.schedule_spectrum_tick(SPECTRUM_TICK);
                return self.sync_playback_position();
            }
            let still_decaying = self.spectrum.decay();
            if still_decaying {
                let bars = *self.spectrum.bars();
                self.publish_spectrum_bars(&bars);
                self.schedule_spectrum_tick(SPECTRUM_TICK);
            } else {
                self.spectrum_timer = None;
                self.clear_spectrum_bars();
            }
            return false;
        }
        self.spectrum.reset();
        self.clear_spectrum_bars();
        if self.needs_position_tick() {
            self.schedule_spectrum_tick(STANDALONE_POSITION_TICK);
            return self.sync_playback_position();
        }
        self.spectrum_timer = None;
        false
    }

    pub(crate) fn apply_meta_batch(&mut self, batch: Vec<(u64, PathBuf, TrackMeta)>) -> bool {
        let current_id = self.queue.current().map(|item| item.id);
        let mut current_touched = false;
        let mut any_changed = false;
        for (id, path, meta) in batch {
            if self.queue.index_of(id).is_none() {
                continue;
            }
            let meta_changed =
                self.queue
                    .update_meta(id, meta.title, meta.artist, meta.album, meta.duration);
            any_changed |= meta_changed;
            let mut cover_changed = false;
            if let Some(cover) = meta.cover {
                let is_current = current_id == Some(id);
                let had_blob = self.cover_blobs.contains_key(&cover.content_hash);
                let prev_hash = self.covers.get(&path).map(|old| old.content_hash);
                self.covers.insert(
                    path,
                    StoredCover {
                        content_hash: cover.content_hash,
                        cached_path: cover.cached_path,
                    },
                );
                let pinned = self.current_cover_hash();
                self.store_cover_blob(cover.content_hash, cover.bytes, pinned);
                cover_changed = prev_hash != Some(cover.content_hash) || (is_current && !had_blob);
                if is_current {
                    any_changed |= cover_changed;
                }
            }
            if current_id == Some(id) && (meta_changed || cover_changed) {
                current_touched = true;
            }
        }
        if current_touched {
            self.sync_mpris();
        }
        any_changed && (current_touched || self.playlist_visible)
    }

    pub(crate) fn apply_engine_event(&mut self, event: EngineEvent) -> bool {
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
                // Stop-after-current overrides auto-advance and repeat, then disarms.
                if self.stop_after_current {
                    self.stop_playback();
                    return true;
                }
                self.go_next(true)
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
                self.undo_toast = None;
                let name = self
                    .queue
                    .current()
                    .map_or_else(String::new, |item| item.title.clone());
                self.show_toast(tr!("toast-cannot-open", name = name, error = message));
                self.sync_mpris();
                true
            }
        }
    }

    pub(crate) fn apply_mpris_command(&mut self, cmd: MprisCommand) -> bool {
        match cmd {
            MprisCommand::Play => self.set_playing(true),
            MprisCommand::Pause => self.set_playing(false),
            MprisCommand::PlayPause => self.toggle_play_pause(),
            MprisCommand::Stop => self.stop_playback(),
            MprisCommand::Next => return self.go_next(false),
            MprisCommand::Previous => return self.go_previous(),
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
                let Some(path) = library::path_of(&uri) else {
                    return false;
                };
                let restored = if self.config.keep_in_background {
                    false
                } else {
                    self.activate(None)
                };
                self.open_paths(
                    vec![path],
                    self.config.open_mode.replaces(),
                    OpenOrigin::External,
                );
                return restored;
            }
            MprisCommand::Raise => return self.activate(None),
            MprisCommand::Quit => {
                self.quit();
                return false;
            }
        }
        true
    }

    pub(crate) fn apply_global_shortcuts_event(&mut self, event: GlobalShortcutsEvent) -> bool {
        match event {
            GlobalShortcutsEvent::Ready {
                portal_version,
                shortcuts,
            } => {
                self.cancel_held_shortcut(true);
                self.global_shortcuts_state = GlobalShortcutsState {
                    status: GlobalShortcutsStatus::Ready,
                    portal_version,
                    can_configure_shortcuts: portal_version >= 2,
                    retry_pending: false,
                    still_declined: false,
                    shortcuts,
                };
                true
            }
            GlobalShortcutsEvent::ShortcutsChanged(shortcuts) => {
                self.global_shortcuts_state.shortcuts = shortcuts;
                true
            }
            GlobalShortcutsEvent::Declined { portal_version } => {
                self.cancel_held_shortcut(true);
                let retry_pending = std::mem::take(&mut self.global_shortcuts_state.retry_pending);
                let still_declined = retry_pending && self.preferences_open;
                self.global_shortcuts_state = GlobalShortcutsState {
                    status: GlobalShortcutsStatus::Declined,
                    portal_version,
                    can_configure_shortcuts: portal_version >= 2,
                    retry_pending: false,
                    still_declined,
                    shortcuts: Vec::new(),
                };
                if retry_pending && !self.preferences_open {
                    self.undo_toast = None;
                    self.show_toast(tr!("toast-global-shortcuts-still-declined"));
                }
                true
            }
            GlobalShortcutsEvent::Unavailable => {
                self.cancel_held_shortcut(true);
                self.global_shortcuts_state = GlobalShortcutsState {
                    status: GlobalShortcutsStatus::Unavailable,
                    portal_version: 0,
                    can_configure_shortcuts: false,
                    retry_pending: false,
                    still_declined: false,
                    shortcuts: Vec::new(),
                };
                true
            }
            GlobalShortcutsEvent::Activated(action) => self.activate_shortcut_action(action),
            GlobalShortcutsEvent::Deactivated(action) => self.deactivate_shortcut_action(action),
            GlobalShortcutsEvent::ConfigureFailed(error) => {
                self.undo_toast = None;
                self.show_toast(tr!("toast-cannot-configure-shortcuts", error = error));
                true
            }
        }
    }

    fn activate_shortcut_action(&mut self, action: ShortcutAction) -> bool {
        self.cancel_held_shortcut(true);
        let changed = self.apply_shortcut_action(action, true);
        if action.is_repeatable() && self.can_repeat_shortcut(action) {
            self.shortcut_repeat
                .arm(&self.sender, action, SHORTCUT_REPEAT_DELAY);
        }
        changed
    }

    fn deactivate_shortcut_action(&mut self, action: ShortcutAction) -> bool {
        if self.shortcut_repeat.active() == Some(action) {
            self.cancel_held_shortcut(true);
        }
        false
    }

    pub(crate) fn step_shortcut_repeat(&mut self, action: ShortcutAction, generation: u64) -> bool {
        if !self.shortcut_repeat.matches(action, generation) {
            return false;
        }
        let changed = self.apply_shortcut_action(action, false);
        if self.can_repeat_shortcut(action) {
            let interval = match action {
                ShortcutAction::SeekForward | ShortcutAction::SeekBackward => SHORTCUT_SEEK_REPEAT,
                _ => SHORTCUT_VOLUME_REPEAT,
            };
            self.shortcut_repeat.arm(&self.sender, action, interval);
        } else {
            let _ = self.shortcut_repeat.take();
        }
        changed
    }

    fn can_repeat_shortcut(&self, action: ShortcutAction) -> bool {
        match action {
            ShortcutAction::SeekForward | ShortcutAction::SeekBackward => self
                .queue
                .current()
                .is_some_and(|track| !self.current_duration(track).is_zero()),
            ShortcutAction::VolumeUp | ShortcutAction::VolumeDown => true,
            _ => false,
        }
    }

    fn cancel_held_shortcut(&mut self, persist_volume: bool) {
        let Some(action) = self.shortcut_repeat.take() else {
            return;
        };
        if persist_volume
            && matches!(
                action,
                ShortcutAction::VolumeUp | ShortcutAction::VolumeDown
            )
        {
            self.persist_state();
        }
    }

    fn apply_shortcut_action(&mut self, action: ShortcutAction, persist: bool) -> bool {
        match action {
            ShortcutAction::Play => self.play_or_restart(),
            ShortcutAction::Pause => self.toggle_pause(),
            ShortcutAction::Stop => {
                self.stop_playback();
                true
            }
            ShortcutAction::Previous => self.jump_previous(),
            ShortcutAction::Next => self.go_next(false),
            ShortcutAction::StopAfterCurrent => self.apply(Message::ToggleStopAfterCurrent),
            ShortcutAction::SeekForward => self.seek_by_percent(SHORTCUT_SEEK_SHARE),
            ShortcutAction::SeekBackward => self.seek_by_percent(-SHORTCUT_SEEK_SHARE),
            ShortcutAction::VolumeUp => self.adjust_volume_step(VOLUME_STEP, persist),
            ShortcutAction::VolumeDown => self.adjust_volume_step(-VOLUME_STEP, persist),
        }
    }

    pub(crate) fn set_open_mode(&mut self, mode: OpenMode) -> bool {
        if self.config.open_mode == mode {
            return false;
        }
        self.config.open_mode = mode;
        config::save(&self.settings, self.config.clone());
        true
    }

    pub(crate) fn set_keep_in_background(&mut self, keep: bool) -> bool {
        if self.config.keep_in_background == keep {
            return false;
        }
        self.config.keep_in_background = keep;
        self.sender.set_keep_in_background(keep);
        self.sync_tray();
        config::save(&self.settings, self.config.clone());
        true
    }

    pub(crate) fn apply_config_changed(&mut self, next: Config) -> bool {
        if self.config == next {
            return false;
        }
        self.config = next;
        self.sender
            .set_keep_in_background(self.config.keep_in_background);
        self.sync_tray();
        true
    }

    pub(crate) fn toggle_play_pause(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        self.set_playing(!self.is_playing());
    }

    pub(crate) fn set_playing(&mut self, play: bool) {
        if self.queue.is_empty() {
            return;
        }
        if self.status == PlaybackStatus::Stopped && play {
            self.load_current(self.last_position, true);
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

    pub(crate) fn play_or_restart(&mut self) -> bool {
        if self.queue.is_empty() {
            return false;
        }
        let selected_first = self.queue.current().is_none()
            && self
                .queue
                .ids()
                .first()
                .copied()
                .is_some_and(|first_id| self.queue.select_id(first_id));
        if selected_first || self.status == PlaybackStatus::Stopped {
            self.load_current(Duration::ZERO, true);
            return true;
        }
        match self.status {
            PlaybackStatus::Playing => self.set_playing(false),
            PlaybackStatus::Paused => {
                self.scrubbing = None;
                self.seek_to(Duration::ZERO);
                self.set_playing(true);
            }
            PlaybackStatus::Stopped => unreachable!("handled above"),
        }
        true
    }

    pub(crate) fn toggle_pause(&mut self) -> bool {
        if self.queue.is_empty() {
            return false;
        }
        match self.status {
            PlaybackStatus::Playing => {
                self.set_playing(false);
                true
            }
            PlaybackStatus::Paused => {
                self.set_playing(true);
                true
            }
            PlaybackStatus::Stopped => false,
        }
    }

    pub(crate) fn jump_previous(&mut self) -> bool {
        if self.queue.len() <= 1 {
            return false;
        }
        self.step_or_restart_previous()
    }

    pub(crate) fn go_next(&mut self, auto_advance: bool) -> bool {
        if !auto_advance && self.queue.len() <= 1 {
            return false;
        }
        let autoplay = auto_advance || self.is_playing();
        if self.queue.advance_next(auto_advance).is_some() {
            if !auto_advance {
                self.reorder.cancel();
                self.clear_selection_state();
            }
            self.load_current(Duration::ZERO, autoplay);
        } else {
            self.stop_playback();
        }
        true
    }

    pub(crate) fn go_previous(&mut self) -> bool {
        if self.queue.len() <= 1 {
            return false;
        }
        if self.current_position() > RESTART_THRESHOLD {
            self.seek_to(Duration::ZERO);
            return true;
        }
        self.step_or_restart_previous()
    }

    fn step_or_restart_previous(&mut self) -> bool {
        let autoplay = self.is_playing();
        if self.queue.step_previous().is_some() {
            self.reorder.cancel();
            self.clear_selection_state();
            self.load_current(Duration::ZERO, autoplay);
            true
        } else if self.queue.current().is_some() {
            self.seek_to(Duration::ZERO);
            true
        } else {
            false
        }
    }

    fn adjust_volume_step(&mut self, delta: f32, persist: bool) -> bool {
        let next = ((self.volume + delta).clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let was_muted = self.muted;
        let was_volume = self.volume;
        self.set_volume(next, persist);
        self.muted != was_muted || (self.volume - was_volume).abs() > f32::EPSILON
    }

    fn seek_by_percent(&mut self, share: f64) -> bool {
        if !share.is_finite() {
            return false;
        }
        let Some(track) = self.queue.current() else {
            return false;
        };
        let duration = self.current_duration(track);
        if duration.is_zero() {
            return false;
        }
        let step = duration.mul_f64(share.abs());
        if step.is_zero() {
            return false;
        }
        let current = self.current_position();
        let target = if share >= 0.0 {
            current.saturating_add(step).min(duration)
        } else {
            current.saturating_sub(step)
        };
        if target == current {
            return false;
        }
        self.scrubbing = None;
        self.seek_to(target);
        true
    }

    pub(crate) fn set_volume(&mut self, volume: f32, persist: bool) {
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

    pub(crate) fn toggle_mute(&mut self) {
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

    pub(crate) fn apply_scrub(&mut self, share: f32, held: bool) {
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

    pub(crate) fn seek_relative(&mut self, delta_secs: i64) {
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

    pub(crate) fn seek_by_micros(&mut self, offset_us: i64) {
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

    pub(crate) fn seek_to(&mut self, position: Duration) {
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
        self.prev_restart_ready = self.queue.len() > 1 && clamped > RESTART_THRESHOLD;
        self.engine.seek(clamped);
        self.mpris.notify_seeked(clamped);
        self.sync_mpris();
    }

    pub(crate) fn apply_waveform_ready(
        &mut self,
        path: PathBuf,
        waveform: Option<waveform::Waveform>,
    ) -> bool {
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
        true
    }
}

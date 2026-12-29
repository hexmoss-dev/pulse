mod core;
mod input;
mod menu_bar;
mod playlist;
mod standalone;
mod windows;

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use meridian_toolkit::{CheckState, Placed, WindowGeometry, WindowState, testing::AppDriver};

use crate::{
    MAX_COVER_BLOBS, Message, Pulse, metadata::tests::test_wav_bytes, queue::RepeatMode,
    spectrum::FFT_SIZE,
};

fn new_driver(dir: &Path) -> AppDriver<Pulse> {
    let state_file = dir.join("state.json");
    let cache_dir = dir.join("cache");
    AppDriver::new(move |sender| Pulse::new_for_test(sender, state_file, cache_dir))
}

fn write_wav(dir: &Path, name: &str, secs: usize) -> std::path::PathBuf {
    let path = dir.join(name);
    fs::write(&path, test_wav_bytes(8_000, 8_000 * secs)).unwrap();
    path
}

fn new_driver_sized(dir: &Path, width: f32, height: f32) -> AppDriver<Pulse> {
    let state_file = dir.join("state.json");
    let cache_dir = dir.join("cache");
    AppDriver::with_size(width, height, move |sender| {
        Pulse::new_for_test(sender, state_file, cache_dir)
    })
}

fn queued_ids(driver: &AppDriver<Pulse>) -> Vec<u64> {
    driver.with(|p| p.queue.items().iter().map(|item| item.id).collect())
}

/// Opens `count` one-second tracks in a 360 px wide window and shows the
/// docked playlist.
fn docked_playlist(dir: &Path, count: usize) -> (AppDriver<Pulse>, Vec<u64>) {
    let tracks: Vec<_> = (1..=count)
        .map(|i| write_wav(dir, &format!("{i:02}-track.wav"), 1))
        .collect();
    let mut driver = new_driver_sized(dir, 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: tracks,
        replace: true,
    });
    driver.run_until("tracks queued and waveform ready", |d| {
        d.with(|p| p.queue.len() == count && p.current_waveform_bins().is_some())
    });
    driver.shortcut("F8");
    driver.settle();
    let ids = queued_ids(&driver);
    (driver, ids)
}

/// Where the docked playlist's rows are, from where its card was laid out.
struct PlaylistRows {
    card: Placed,
    count: usize,
}

impl PlaylistRows {
    fn of(driver: &AppDriver<Pulse>) -> Self {
        Self {
            card: driver.with(|p| p.test_places["playlist"]),
            count: driver.with(|p| p.queue.len()),
        }
    }

    fn height(&self) -> f32 {
        let lines = self.count.saturating_sub(1) as f32;
        (self.card.height - lines) / self.count.max(1) as f32
    }

    fn y(&self, index: usize) -> f32 {
        self.card.y + index as f32 * (self.height() + 1.0) + self.height() / 2.0
    }

    fn below_last(&self) -> f32 {
        self.card.y + self.card.height + 12.0
    }

    fn middle_x(&self) -> f32 {
        self.card.x + self.card.width / 2.0
    }

    /// The drag handle sits after the row's padding, and after the row's
    /// check (20 px and 8 px of spacing) while choosing rows.
    fn handle_x(&self, choosing: bool) -> f32 {
        let check = if choosing { 28.0 } else { 0.0 };
        self.card.x + 20.0 + check
    }
}

#[test]
fn empty_state_shows_open_actions() {
    let dir = tempfile::tempdir().unwrap();
    let driver = new_driver(dir.path());
    assert!(driver.shows("No Audio Queued"), "{:?}", driver.texts());
    assert!(driver.shows("Open Files…"));
    assert!(driver.shows("Open Folder…"));
}

#[test]
fn adding_tracks_updates_now_playing_and_transport_controls() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_wav(dir.path(), "01-sunrise.wav", 2);
    let second = write_wav(dir.path(), "02-sunset.wav", 3);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![first.clone(), second.clone()],
        replace: true,
    });
    driver.run_until("tracks queued and waveform ready", |d| {
        d.with(|p| p.queue.len() == 2 && p.current_waveform_bins().is_some())
    });

    assert!(driver.shows("01-sunrise"), "{:?}", driver.texts());
    assert!(driver.with(Pulse::is_playing));

    // Pause and resume via UI button.
    driver.press("Pause");
    assert!(!driver.with(Pulse::is_playing));
    driver.press("Play");
    assert!(driver.with(Pulse::is_playing));

    // Step next and previous.
    driver.press("Next Track");
    assert!(driver.shows("02-sunset"), "{:?}", driver.texts());
    driver.press("Previous Track");
    assert!(driver.shows("01-sunrise"), "{:?}", driver.texts());

    // Shuffle toggle and Repeat cycle.
    assert_eq!(driver.check_state("Shuffle"), Some(CheckState::Unchecked));
    driver.press("Shuffle");
    assert!(driver.with(|p| p.queue.shuffle()));
    assert_eq!(driver.check_state("Shuffle"), Some(CheckState::Checked));
    assert_eq!(
        driver.check_state("Repeat Off"),
        Some(CheckState::Unchecked)
    );
    driver.press("Repeat Off");
    assert_eq!(driver.with(|p| p.queue.repeat()), RepeatMode::Queue);
    assert_eq!(
        driver.check_state("Repeat Playlist"),
        Some(CheckState::Checked)
    );
    driver.press("Repeat Playlist");
    assert_eq!(driver.with(|p| p.queue.repeat()), RepeatMode::One);
    assert_eq!(driver.check_state("Repeat One"), Some(CheckState::Checked));
    driver.press("Repeat One");
    assert_eq!(driver.with(|p| p.queue.repeat()), RepeatMode::Off);
    assert_eq!(
        driver.check_state("Repeat Off"),
        Some(CheckState::Unchecked)
    );
}

#[test]
fn queue_panel_supports_reordering_removing_and_clearing() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_wav(dir.path(), "alpha.wav", 1);
    let second = write_wav(dir.path(), "beta.wav", 1);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![first, second],
        replace: true,
    });
    driver.run_until("tracks queued", |d| d.with(|p| p.queue.len() == 2));

    assert!(!driver.with(|p| p.playlist_visible));
    assert!(!driver.shows("Track Actions"));
    driver.shortcut("F8");
    assert!(driver.with(|p| p.playlist_visible));
    assert!(driver.shows("Playlist"), "{:?}", driver.texts());
    assert!(driver.shows("2 tracks"), "{:?}", driver.texts());

    let ids = queued_ids(&driver);
    driver.press_nth("Track Actions", 1);
    driver.press("Move Up");
    assert_eq!(queued_ids(&driver), [ids[1], ids[0]]);

    driver.press_nth("Track Actions", 0);
    driver.press("Remove from Playlist");
    assert_eq!(driver.with(|p| p.queue.len()), 1);

    driver.press("Clear Playlist");
    assert!(driver.shows("Clear Playlist?"));
    driver.press("Clear");
    assert!(driver.with(|p| p.queue.is_empty()));
    assert!(driver.shows("No Audio Queued"));
}

#[test]
fn live_spectrum_updates_while_playing_and_parks_when_paused_or_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "tone.wav", 2);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track playing", |d| d.with(Pulse::is_playing));

    // Inject an active 440 Hz tone into the engine's PCM tap and tick the spectrum.
    let tone: Vec<f32> = (0..FFT_SIZE)
        .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.8)
        .collect();
    driver.with(|p| p.engine.push_test_pcm(&tone, 48_000));
    driver.send(Message::SpectrumTick);

    let active_peak = driver.with(|p| {
        p.spectrum_handle
            .values()
            .into_iter()
            .fold(0.0_f32, f32::max)
    });
    assert!(
        active_peak > 0.3,
        "spectrum bars should rise while playing, got max {active_peak}"
    );

    // Pausing decays spectrum to zero and cancels the timer cleanly.
    driver.press("Pause");
    driver.run_until("spectrum parks at zero after pause", |d| {
        d.with(|p| {
            p.spectrum_timer.is_none() && p.spectrum_handle.values().iter().all(|&v| v == 0.0)
        })
    });

    // Resume, pump again, then mark window suspended (hidden) -> immediate clear & park.
    driver.press("Play");
    driver.with(|p| p.engine.push_test_pcm(&tone, 48_000));
    driver.send(Message::SpectrumTick);
    assert!(
        driver.with(|p| p.spectrum_handle.values().iter().any(|&v| v > 0.2)),
        "spectrum active again after resume"
    );

    let mut hidden = WindowState::default();
    hidden.suspended = true;
    driver.send(Message::WindowChanged(
        WindowGeometry::new(900.0, 620.0).state(hidden),
    ));
    assert!(driver.with(|p| p.spectrum_timer.is_none()));
    assert!(driver.with(|p| p.spectrum_handle.values().iter().all(|&v| v == 0.0)));
}

#[test]
fn spectrum_tick_updates_levels_in_place_without_rebuilding_body() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "in-place.wav", 2);
    let driver = new_driver(dir.path());
    let tone: Vec<f32> = (0..FFT_SIZE)
        .map(|i| (i as f32 * 880.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.7)
        .collect();

    let mut app = Pulse::new_for_test(
        driver.sender(),
        dir.path().join("state2.json"),
        dir.path().join("cache2"),
    );
    app.apply(Message::CollectedPaths {
        generation: app.open_generation,
        paths: vec![track],
        replace: true,
        origin: crate::OpenOrigin::External,
    });
    app.engine.push_test_pcm(&tone, 48_000);
    assert!(!meridian_toolkit::App::update_changed(
        &mut app,
        Message::SpectrumTick
    ));
    assert!(app.spectrum_handle.values().iter().any(|&v| v > 0.2));
}

#[test]
fn silent_spectrum_tick_skips_redundant_levels_handle_redraw() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = docked_playlist(dir.path(), 1);
    driver.with(|p| p.test_spectrum_publishes.set(0));
    driver.send(Message::SpectrumTick);
    driver.send(Message::SpectrumTick);
    assert_eq!(
        driver.with(|p| p.test_spectrum_publishes.get()),
        0,
        "bit-equal silent spectrum bars must not republish LevelsHandle"
    );

    let tone: Vec<f32> = (0..FFT_SIZE)
        .map(|i| (i as f32 * 880.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.7)
        .collect();
    driver.with(|p| p.engine.push_test_pcm(&tone, 48_000));
    driver.send(Message::SpectrumTick);
    assert_eq!(driver.with(|p| p.test_spectrum_publishes.get()), 1);
}

#[test]
fn deck_and_docked_header_memos_skip_rebuilds_during_sub_bar_scrubbing() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-long.wav", 4);
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track and waveform ready", |d| {
        d.with(|p| p.queue.len() == 1 && p.current_waveform_bins().is_some())
    });
    driver.shortcut("F8");
    driver.settle();

    // Move scrub into a mid-bar position, settle once, then reset all memo counters.
    driver.send(Message::Scrub(0.500_0, true));
    driver.settle();
    driver.with(|p| {
        p.test_now_playing_built.set(0);
        p.test_waveform_bars_built.set(0);
        p.test_controls_built.set(0);
        p.test_docked_header_built.set(0);
    });

    // Sub-bar scrub steps stay inside the same split_bars bucket (128 bars => step < 0.0078).
    for offset in [0.500_5, 0.501_0, 0.501_5, 0.502_0] {
        driver.send(Message::Scrub(offset, true));
    }
    driver.settle();
    assert_eq!(driver.with(|p| p.test_now_playing_built.get()), 0);
    assert_eq!(driver.with(|p| p.test_waveform_bars_built.get()), 0);
    assert_eq!(driver.with(|p| p.test_controls_built.get()), 0);
    assert_eq!(driver.with(|p| p.test_docked_header_built.get()), 0);

    // Crossing into a different waveform bar rebuilds only waveform bars.
    driver.send(Message::Scrub(0.75, true));
    driver.settle();
    assert_eq!(driver.with(|p| p.test_now_playing_built.get()), 0);
    assert_eq!(driver.with(|p| p.test_waveform_bars_built.get()), 1);
    assert_eq!(driver.with(|p| p.test_controls_built.get()), 0);
    assert_eq!(driver.with(|p| p.test_docked_header_built.get()), 0);
}

#[test]
fn scrub_and_state_persistence_restore_queue_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "saved.wav", 4);

    {
        let mut driver = new_driver(dir.path());
        driver.send(Message::OpenPaths {
            paths: vec![track.clone()],
            replace: true,
        });
        driver.run_until("waveform ready", |d| {
            d.with(|p| p.current_waveform_bins().is_some())
        });
        driver.send(Message::Scrub(0.5, false));
        driver.send(Message::SetVolume(0.6));
        driver.press("Pause");
        assert_eq!(driver.with(|p| p.last_position), Duration::from_secs(2));
    }

    // Reopen a fresh Pulse instance against the same state directory.
    let restored = new_driver(dir.path());
    assert_eq!(restored.with(|p| p.queue.len()), 1);
    assert_eq!(
        restored.with(|p| p.queue.current().map(|item| item.path.clone())),
        Some(track)
    );
    assert!((restored.with(|p| p.volume) - 0.6).abs() < 1e-4);
    assert!(!restored.with(Pulse::is_playing));
}

#[test]
fn clear_empty_queue_is_noop_and_volume_scrub_persists_only_on_release() {
    let dir = tempfile::tempdir().unwrap();
    let state_file = dir.path().join("state.json");
    let mut driver = new_driver(dir.path());

    driver.send(Message::ClearQueue);
    assert!(!driver.shows("Playlist cleared"));

    driver.send(Message::ScrubVolume(0.4, true));
    assert!((driver.with(|p| p.volume) - 0.4).abs() < 1e-4);
    assert!(
        !state_file.exists(),
        "dragging volume slider must not fsync state on every motion tick"
    );

    driver.send(Message::ScrubVolume(0.4, false));
    assert!(
        state_file.exists(),
        "releasing volume slider persists state"
    );
}

#[test]
fn drop_hover_and_mpris_position_update_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "sample.wav", 5);
    let driver = new_driver(dir.path());

    let mut app = Pulse::new_for_test(
        driver.sender(),
        dir.path().join("state3.json"),
        dir.path().join("cache3"),
    );

    // Drop hover toggles once and clears on drop.
    assert!(meridian_toolkit::App::update_changed(
        &mut app,
        Message::DropHover(crate::DropState::HoveringPlayer)
    ));
    assert_eq!(app.drop_state, crate::DropState::HoveringPlayer);
    assert!(!meridian_toolkit::App::update_changed(
        &mut app,
        Message::DropHover(crate::DropState::HoveringPlayer)
    ));
    assert!(meridian_toolkit::App::update_changed(
        &mut app,
        Message::DropFiles {
            paths: vec![track.clone()],
            from_playlist: false,
        }
    ));
    assert_eq!(app.drop_state, crate::DropState::Idle);

    // Seeking updates live MPRIS position without waiting for a metadata change.
    app.apply(Message::CollectedPaths {
        generation: app.open_generation,
        paths: vec![track],
        replace: true,
        origin: crate::OpenOrigin::External,
    });
    app.seek_to(Duration::from_secs(3));
    assert_eq!(app.mpris.position_us(), 3_000_000);
}

#[test]
fn scrub_nan_does_not_panic_and_zero_duration_forward_seek_does_not_rewind() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "unknown-dur.wav", 10);
    let driver = new_driver(dir.path());
    let mut app = Pulse::new_for_test(
        driver.sender(),
        dir.path().join("state4.json"),
        dir.path().join("cache4"),
    );
    app.apply(Message::CollectedPaths {
        generation: app.open_generation,
        paths: vec![track],
        replace: true,
        origin: crate::OpenOrigin::External,
    });
    app.last_position = Duration::from_secs(12);
    app.status = crate::mpris::PlaybackStatus::Paused;

    app.apply(Message::SeekBy(5));
    assert_eq!(app.last_position, Duration::from_secs(17));

    app.apply(Message::Scrub(f32::NAN, true));
    app.apply(Message::Scrub(f32::NAN, false));
    assert_eq!(
        app.displayed_position(Duration::from_secs(10)),
        Duration::from_secs(17)
    );
}

#[test]
fn unmuting_from_zero_volume_restores_audible_level() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "vol.wav", 2);
    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track queued", |d| d.with(|p| p.queue.len() == 1));

    driver.send(Message::SetVolume(0.6));
    driver.send(Message::SetVolume(0.0));
    assert!(!driver.with(|p| p.muted));
    assert!(driver.with(|p| p.volume <= 1e-4));

    driver.press("Unmute");
    assert!(!driver.with(|p| p.muted));
    assert!(
        driver.with(|p| (p.volume - 0.6).abs() < 1e-4),
        "expected audible volume restored to 0.6, got {}",
        driver.with(|p| p.volume)
    );
}

#[test]
fn cancel_scrub_and_stale_open_batches_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_wav(dir.path(), "first.wav", 5);
    let stale = write_wav(dir.path(), "stale.wav", 5);
    let driver = new_driver(dir.path());
    let mut app = Pulse::new_for_test(
        driver.sender(),
        dir.path().join("state5.json"),
        dir.path().join("cache5"),
    );

    app.apply(Message::CollectedPaths {
        generation: app.open_generation,
        paths: vec![first],
        replace: true,
        origin: crate::OpenOrigin::External,
    });
    app.apply(Message::WaveformReady {
        path: app.queue.current().unwrap().path.clone(),
        waveform: Some(crate::waveform::Waveform {
            bins: vec![0.5; crate::waveform::WAVEFORM_BINS],
            duration: Duration::from_secs(10),
        }),
    });
    app.apply(Message::Scrub(0.5, true));
    assert_eq!(
        app.displayed_position(Duration::from_secs(10)),
        Duration::from_secs(5)
    );
    app.apply(Message::CancelScrub);
    assert_eq!(
        app.displayed_position(Duration::from_secs(10)),
        Duration::ZERO
    );

    // Advance open_generation as a replace open would; stale batch is dropped.
    app.open_generation = app.open_generation.wrapping_add(1);
    assert!(!app.apply(Message::CollectedPaths {
        generation: app.open_generation.wrapping_sub(1),
        paths: vec![stale],
        replace: true,
        origin: crate::OpenOrigin::External,
    }));
    assert_eq!(app.queue.len(), 1);
}

#[test]
fn mpris_raise_command_requests_window_activation() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver(dir.path());
    assert_eq!(driver.raised_count(), 0);

    driver.send(Message::Mpris(crate::mpris::MprisCommand::Raise));
    assert_eq!(driver.raised_count(), 1);

    let mut app = Pulse::new_for_test(
        driver.sender(),
        dir.path().join("state-raise.json"),
        dir.path().join("cache-raise"),
    );
    assert!(!meridian_toolkit::App::update_changed(
        &mut app,
        Message::Mpris(crate::mpris::MprisCommand::Raise),
    ));
    driver.settle();
    assert_eq!(driver.raised_count(), 2);
}

#[test]
fn spectrum_resumes_after_window_unsuspends_even_when_body_runs_first() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "resume-spec.wav", 2);
    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track playing", |d| d.with(Pulse::is_playing));

    let hidden = WindowState::default().suspended(true);
    driver.send(Message::WindowChanged(
        WindowGeometry::new(360.0, 320.0).state(hidden),
    ));
    assert!(driver.with(|p| p.spectrum_timer.is_none()));

    // Render body while visible (driver context suspended == false) before WindowChanged arrives.
    driver.settle();
    let visible = WindowState::default().suspended(false);
    driver.send(Message::WindowChanged(
        WindowGeometry::new(360.0, 320.0).state(visible),
    ));
    assert!(
        driver.with(|p| p.spectrum_timer.is_some()),
        "spectrum timer must restart when window unsuspends"
    );
}

#[test]
fn play_after_seek_while_stopped_preserves_seek_position() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "seek-stopped.wav", 4);
    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("waveform ready", |d| {
        d.with(|p| p.current_waveform_bins().is_some())
    });

    driver.send(Message::Stop);
    assert_eq!(
        driver.with(|p| p.status),
        crate::mpris::PlaybackStatus::Stopped
    );
    driver.send(Message::Scrub(0.5, false));
    assert_eq!(driver.with(|p| p.last_position), Duration::from_secs(2));

    driver.press("Play");
    assert!(driver.with(Pulse::is_playing));
    assert_eq!(driver.with(|p| p.last_position), Duration::from_secs(2));
}

#[test]
fn async_restore_prunes_unavailable_files_while_preserving_current_and_position() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "a.wav", 4);
    let b = write_wav(dir.path(), "b.wav", 4);
    let missing = dir.path().join("gone.wav");
    let state_file = dir.path().join("state.json");
    let immediate_state_file = dir.path().join("state-immediate.json");
    let persisted = crate::queue::PersistedState {
        paths: vec![missing, a.clone(), b.clone()],
        current: Some(1),
        position_ms: 1500,
        ..crate::queue::PersistedState::default()
    };
    crate::queue::save_state(&state_file, &persisted);
    crate::queue::save_state(&immediate_state_file, &persisted);

    let mut driver = new_driver(dir.path());
    // Queue populates immediately in memory before any background prune message runs.
    let immediate = Pulse::new_for_test(
        driver.sender(),
        immediate_state_file,
        dir.path().join("cache-immediate"),
    );
    assert_eq!(immediate.queue.len(), 3);
    assert_eq!(
        immediate.queue.current().map(|item| item.path.clone()),
        Some(a.clone())
    );
    // Background task prunes the missing file while keeping current track and resume position.
    driver.run_until("missing track pruned off-thread", |d| {
        d.with(|p| p.queue.len() == 2)
    });
    assert_eq!(
        driver.with(|p| p.queue.current().map(|item| item.path.clone())),
        Some(a)
    );
    assert_eq!(
        driver.with(|p| p.last_position),
        Duration::from_millis(1500)
    );
}

#[test]
fn stale_meta_batch_does_not_leak_covers() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "a.wav", 1);
    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![track.clone()],
        replace: true,
    });
    driver.run_until("queued", |d| d.with(|p| p.queue.len() == 1));
    let removed_id = driver.with(|p| p.queue.items()[0].id);
    driver.send(Message::RemoveTrack(removed_id));
    assert!(driver.with(|p| p.queue.is_empty()));

    driver.send(Message::MetaBatch(vec![(
        removed_id,
        track,
        crate::metadata::TrackMeta {
            title: "Ghost".to_owned(),
            artist: None,
            album: None,
            duration: None,
            cover: Some(crate::metadata::CoverArt {
                bytes: std::sync::Arc::from([1_u8, 2, 3, 4]),
                content_hash: 42,
                cached_path: None,
            }),
        },
    )]));
    assert!(driver.with(|p| p.covers.is_empty() && p.cover_blobs.is_empty()));
}

fn meta_with_cover(
    title: impl Into<String>,
    content_hash: u64,
    fill: u8,
) -> crate::metadata::TrackMeta {
    crate::metadata::TrackMeta {
        title: title.into(),
        artist: None,
        album: None,
        duration: None,
        cover: Some(crate::metadata::CoverArt {
            bytes: std::sync::Arc::from(vec![fill; 1024]),
            content_hash,
            cached_path: None,
        }),
    }
}

#[test]
fn cover_blob_cache_caps_memory_pins_current_and_skips_inactive_repaints() {
    let dir = tempfile::tempdir().unwrap();
    let count = MAX_COVER_BLOBS + 8;
    let paths: Vec<PathBuf> = (0..count)
        .map(|idx| dir.path().join(format!("track-{idx:03}.wav")))
        .collect();
    let driver = new_driver(dir.path());
    let mut pulse = Pulse::new_for_test(
        driver.sender(),
        dir.path().join("state-cover.json"),
        dir.path().join("cache-cover"),
    );
    pulse.playlist_visible = true;
    let ids = pulse.queue.append(paths.clone());

    let current_changed = pulse.apply_meta_batch(vec![(
        ids[0],
        paths[0].clone(),
        meta_with_cover("track-000", 10_000, 0xAA),
    )]);
    assert!(current_changed, "current track cover update must repaint");

    let inactive_id = ids[1];
    let inactive_changed = pulse.apply_meta_batch(vec![(
        inactive_id,
        paths[1].clone(),
        meta_with_cover("track-001", 10_001, 0xBB),
    )]);
    assert!(
        !inactive_changed,
        "non-current cover-only metadata batch must not trigger UI repaint"
    );

    let batch: Vec<_> = (2..count)
        .map(|idx| {
            let fill = u8::try_from(idx % 251).unwrap();
            (
                ids[idx],
                paths[idx].clone(),
                meta_with_cover(format!("track-{idx:03}"), 10_000 + idx as u64, fill),
            )
        })
        .collect();
    let _ = pulse.apply_meta_batch(batch);
    assert!(
        pulse.cover_blobs.len() <= MAX_COVER_BLOBS,
        "cover_blobs ({}) must not exceed MAX_COVER_BLOBS ({MAX_COVER_BLOBS})",
        pulse.cover_blobs.len()
    );
    assert!(
        pulse.cover_blobs.contains_key(&10_000),
        "currently playing track's cover blob must stay pinned"
    );
    assert!(
        !pulse.cover_blobs.contains_key(&10_001),
        "oldest non-pinned cover blob must be evicted once cap is exceeded"
    );

    // Switching to an evicted track and re-delivering its cover blob must trigger a repaint.
    assert!(pulse.queue.select_id(inactive_id));
    let reloaded = pulse.apply_meta_batch(vec![(
        inactive_id,
        paths[1].clone(),
        meta_with_cover("track-001", 10_001, 0xBB),
    )]);
    assert!(
        reloaded,
        "reloading an evicted cover for the now-current track must repaint"
    );
    assert!(pulse.current_cover().is_some());
}

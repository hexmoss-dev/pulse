use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use meridian_toolkit::{CheckState, OpenTarget, WindowGeometry, WindowState, testing::AppDriver};

use crate::{
    Message, Pulse, metadata::tests::test_wav_bytes, queue::RepeatMode, spectrum::FFT_SIZE,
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
        driver.check_state("Repeat Queue"),
        Some(CheckState::Checked)
    );
    driver.press("Repeat Queue");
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

    assert_eq!(driver.check_state("Queue"), Some(CheckState::Unchecked));
    driver.press("Queue");
    assert!(driver.with(|p| p.queue_open));
    assert_eq!(driver.check_state("Queue"), Some(CheckState::Checked));
    assert!(driver.shows("Up Next"), "{:?}", driver.texts());

    let ids: Vec<u64> = driver.with(|p| p.queue.items().iter().map(|item| item.id).collect());
    driver.press_nth("Track Actions", 1);
    driver.press("Move Up");
    let moved: Vec<u64> = driver.with(|p| p.queue.items().iter().map(|item| item.id).collect());
    assert_eq!(moved, [ids[1], ids[0]]);

    driver.press_nth("Track Actions", 0);
    driver.press("Remove from Queue");
    assert_eq!(driver.with(|p| p.queue.len()), 1);

    driver.press("Clear Queue");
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
    });
    app.engine.push_test_pcm(&tone, 48_000);
    assert!(!meridian_toolkit::App::update_changed(
        &mut app,
        Message::SpectrumTick
    ));
    assert!(app.spectrum_handle.values().iter().any(|&v| v > 0.2));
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
fn open_targets_collects_local_paths_and_ignores_uris() {
    let targets = [
        OpenTarget::Uri("https://example.com/stream.ogg".to_owned()),
        OpenTarget::Path(PathBuf::from("/tmp/track-1.flac")),
        OpenTarget::Path(PathBuf::from("/tmp/track-2.mp3")),
    ];
    let messages = super::open_targets(&targets);
    assert_eq!(messages.len(), 1);
    assert!(matches!(
        &messages[0],
        Message::OpenPaths { paths, replace: true }
            if paths == &[PathBuf::from("/tmp/track-1.flac"), PathBuf::from("/tmp/track-2.mp3")]
    ));

    assert!(
        super::open_targets(&[OpenTarget::Uri("https://example.com/a.ogg".to_owned())]).is_empty()
    );
    assert!(super::open_targets(&[]).is_empty());
}

#[test]
fn clear_empty_queue_is_noop_and_volume_scrub_persists_only_on_release() {
    let dir = tempfile::tempdir().unwrap();
    let state_file = dir.path().join("state.json");
    let mut driver = new_driver(dir.path());

    driver.send(Message::ClearQueue);
    assert!(!driver.shows("Queue cleared"));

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
fn drop_hover_responsive_layout_and_mpris_position_update_cleanly() {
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
        Message::DropHover(true)
    ));
    assert_eq!(app.drop_state, crate::DropState::Hovering);
    assert!(!meridian_toolkit::App::update_changed(
        &mut app,
        Message::DropHover(true)
    ));
    assert!(meridian_toolkit::App::update_changed(
        &mut app,
        Message::DropFiles(vec![track.clone()])
    ));
    assert_eq!(app.drop_state, crate::DropState::Idle);

    // Responsive layout rebuilds only on page-size tier transitions.
    assert!(meridian_toolkit::App::update_changed(
        &mut app,
        Message::StageSized(380.0, 400.0)
    ));
    let layout = app.layout.expect("stage layout set");
    assert!(layout.compact_width);
    assert_eq!(layout.height_tier, crate::HeightTier::Compact);
    assert!(!meridian_toolkit::App::update_changed(
        &mut app,
        Message::StageSized(390.0, 420.0)
    ));
    assert!(meridian_toolkit::App::update_changed(
        &mut app,
        Message::StageSized(360.0, 280.0)
    ));
    assert_eq!(
        app.layout.expect("stage layout set").height_tier,
        crate::HeightTier::UltraCompact
    );
    assert!(meridian_toolkit::App::update_changed(
        &mut app,
        Message::StageSized(900.0, 560.0)
    ));
    let wide = app.layout.expect("stage layout set");
    assert!(!wide.compact_width);
    assert_eq!(wide.height_tier, crate::HeightTier::Regular);

    // Seeking updates live MPRIS position without waiting for a metadata change.
    app.apply(Message::CollectedPaths {
        generation: app.open_generation,
        paths: vec![track],
        replace: true,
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
    }));
    assert_eq!(app.queue.len(), 1);
}

fn new_driver_sized(dir: &Path, width: f32, height: f32) -> AppDriver<Pulse> {
    let state_file = dir.join("state.json");
    let cache_dir = dir.join("cache");
    AppDriver::with_size(width, height, move |sender| {
        Pulse::new_for_test(sender, state_file, cache_dir)
    })
}

#[test]
fn stage_width_stays_stable_across_short_and_long_song_titles() {
    let dir = tempfile::tempdir().unwrap();
    let short = write_wav(dir.path(), "Hi.wav", 2);
    let long = write_wav(
        dir.path(),
        "Symphony No 9 in D Minor Op 125 Movement IV Presto Allegro Assai Remastered.wav",
        2,
    );

    let mut driver = new_driver_sized(dir.path(), 900.0, 620.0);
    driver.send(Message::OpenPaths {
        paths: vec![short, long],
        replace: true,
    });
    driver.run_until("tracks queued and placed", |d| {
        d.with(|p| p.queue.len() == 2 && p.test_places.contains_key("waveform"))
    });
    let short_width = driver.with(|p| p.test_places["waveform"].width);

    driver.press("Next Track");
    driver.settle();
    let long_width = driver.with(|p| p.test_places["waveform"].width);

    assert!(
        (short_width - long_width).abs() <= 1.0,
        "waveform width changed with song title: short={short_width}, long={long_width}"
    );
    assert!(
        (short_width - 480.0).abs() <= 1.0,
        "waveform should fill STAGE_MAX_WIDTH=480 on 900px window, got {short_width}"
    );
}

#[test]
fn minimum_window_and_mid_height_keep_all_controls_visible() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-compact.wav", 2);

    let mut driver = new_driver_sized(dir.path(), 360.0, 420.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track placed at min size", |d| {
        d.with(|p| {
            p.queue.len() == 1
                && p.test_places.contains_key("transport")
                && p.test_places.contains_key("volume")
        })
    });

    for (w, h) in [
        (360.0_f32, 420.0_f32),
        (360.0, 520.0),
        (360.0, 340.0),
        (900.0, 620.0),
    ] {
        driver.resize(w, h);
        driver.settle();
        let transport = driver.with(|p| p.test_places["transport"]);
        let volume = driver.with(|p| p.test_places["volume"]);
        assert!(
            transport.y >= 44.0 && transport.y + transport.height <= h,
            "transport out of bounds at {w}x{h}: {transport:?}"
        );
        assert!(
            volume.y >= 44.0 && volume.y + volume.height <= h,
            "volume out of bounds at {w}x{h}: {volume:?}"
        );
    }

    // Opening docked Queue on a 700px window shrinks inner page width below COMPACT_PAGE_WIDTH_MAX.
    driver.resize(700.0, 620.0);
    driver.press("Queue");
    driver.settle();
    assert!(
        driver.with(|p| p.layout.is_some_and(|l| l.compact_width)),
        "docked queue on 700px window should activate compact page width"
    );
}

#[test]
fn shrinking_from_regular_window_to_compact_keeps_all_controls_visible() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-shrink.wav", 2);

    let mut driver = new_driver_sized(dir.path(), 900.0, 620.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track placed at regular size", |d| {
        d.with(|p| {
            p.queue.len() == 1
                && p.test_places.contains_key("transport")
                && p.test_places.contains_key("volume")
        })
    });
    driver.settle();
    assert_eq!(
        driver.with(|p| p.layout.map(|l| l.height_tier)),
        Some(crate::HeightTier::Regular),
        "900x620 should start in Regular tier"
    );

    for (w, h, expected_tier) in [
        (360.0_f32, 420.0_f32, crate::HeightTier::Compact),
        (360.0, 520.0, crate::HeightTier::Compact),
        (360.0, 340.0, crate::HeightTier::UltraCompact),
        (900.0, 620.0, crate::HeightTier::Regular),
    ] {
        driver.resize(w, h);
        driver.settle();
        let tier = driver.with(|p| p.layout.map(|l| l.height_tier));
        assert_eq!(
            tier,
            Some(expected_tier),
            "expected {expected_tier:?} after resizing to {w}x{h}, got {tier:?}"
        );
        let transport = driver.with(|p| p.test_places["transport"]);
        let volume = driver.with(|p| p.test_places["volume"]);
        assert!(
            transport.y >= 44.0 && transport.y + transport.height <= h,
            "transport clipped at {w}x{h}: {transport:?}"
        );
        assert!(
            volume.y >= 44.0 && volume.y + volume.height <= h,
            "volume clipped at {w}x{h}: {volume:?}"
        );
    }
}

#[test]
fn window_height_overrides_inflated_stage_size_and_clamps_width_with_queue_open() {
    let dir = tempfile::tempdir().unwrap();
    let driver = new_driver(dir.path());
    let mut app = Pulse::new_for_test(
        driver.sender(),
        dir.path().join("state-shrink.json"),
        dir.path().join("cache-shrink"),
    );

    // When shrinking from Regular under touch density, the inner page child's
    // minimum height stays above the tier threshold, so StageSized reports an
    // inflated height. HeightTier must follow the window height from
    // WindowChanged and Context without latching in Regular.
    app.apply(Message::WindowChanged(WindowGeometry::new(900.0, 620.0)));
    app.apply(Message::StageSized(900.0, 570.0));
    assert_eq!(
        app.layout.map(|l| l.height_tier),
        Some(crate::HeightTier::Regular)
    );
    assert!(app.apply(Message::WindowChanged(WindowGeometry::new(360.0, 420.0))));
    assert_eq!(
        app.layout.map(|l| l.height_tier),
        Some(crate::HeightTier::Compact)
    );
    app.apply(Message::StageSized(360.0, 520.0));
    assert_eq!(
        app.layout.map(|l| l.height_tier),
        Some(crate::HeightTier::Compact)
    );
    assert!(app.layout.is_some_and(|l| l.compact_width));

    assert!(app.apply(Message::WindowChanged(WindowGeometry::new(360.0, 340.0))));
    assert_eq!(
        app.layout.map(|l| l.height_tier),
        Some(crate::HeightTier::UltraCompact)
    );
    assert!(app.apply(Message::WindowChanged(WindowGeometry::new(900.0, 620.0))));
    assert_eq!(
        app.layout.map(|l| l.height_tier),
        Some(crate::HeightTier::Regular)
    );

    // Shrinking a wide window while the queue is open must clamp stage_width
    // immediately so compact_width updates without waiting for StageSized.
    app.queue_open = true;
    app.apply(Message::StageSized(580.0, 570.0));
    assert!(app.layout.is_some_and(|l| !l.compact_width));
    assert!(app.apply(Message::WindowChanged(WindowGeometry::new(380.0, 620.0))));
    assert!(app.layout.is_some_and(|l| l.compact_width));
}

#[test]
fn queue_panel_shows_empty_state_pins_footer_and_reorders_by_keyboard() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver_sized(dir.path(), 900.0, 500.0);

    // Empty queue panel shows empty state copy and Hide Queue in window menu.
    driver.press("Queue");
    assert!(driver.shows("Tracks you open or add appear here."));
    driver.press("Window Menu");
    assert!(driver.shows("Hide Queue"), "{:?}", driver.texts());
    driver.press("Hide Queue");
    assert!(!driver.with(|p| p.queue_open));
    assert_eq!(driver.check_state("Queue"), Some(CheckState::Unchecked));
    driver.press("Window Menu");
    assert!(driver.shows("Show Queue"), "{:?}", driver.texts());
    driver.press("Show Queue");
    assert!(driver.with(|p| p.queue_open));
    assert_eq!(driver.check_state("Queue"), Some(CheckState::Checked));

    // Many tracks still keep the Add Files/Folder footer pinned inside the window.
    let paths: Vec<PathBuf> = (1..=30)
        .map(|i| write_wav(dir.path(), &format!("{i:02}-track.wav"), 1))
        .collect();
    driver.send(Message::OpenPaths {
        paths,
        replace: true,
    });
    driver.run_until("30 tracks queued", |d| d.with(|p| p.queue.len() == 30));
    driver.settle();
    let footer = driver.with(|p| p.test_places["queue-footer"]);
    assert!(
        footer.y + footer.height <= 500.0,
        "queue footer scrolled off bottom: {footer:?}"
    );

    // Focusing a queue row and pressing Alt+Up moves it up.
    let first_two: Vec<u64> =
        driver.with(|p| p.queue.items().iter().take(2).map(|item| item.id).collect());
    driver.focus("02-track");
    driver.shortcut("<Alt>Up");
    let reordered: Vec<u64> =
        driver.with(|p| p.queue.items().iter().take(2).map(|item| item.id).collect());
    assert_eq!(reordered, [first_two[1], first_two[0]]);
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

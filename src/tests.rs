use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use meridian_toolkit::{OpenTarget, WindowGeometry, WindowState, testing::AppDriver};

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
    assert!(driver.shows("2 tracks"), "{:?}", driver.texts());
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
    driver.press("Shuffle");
    assert!(driver.with(|p| p.queue.shuffle()));
    driver.press("Repeat Off");
    assert_eq!(driver.with(|p| p.queue.repeat()), RepeatMode::Queue);
    driver.press("Repeat Queue");
    assert_eq!(driver.with(|p| p.queue.repeat()), RepeatMode::One);
    driver.press("Repeat One");
    assert_eq!(driver.with(|p| p.queue.repeat()), RepeatMode::Off);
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

    driver.press("Queue");
    assert!(driver.with(|p| p.queue_open));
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

    // Responsive layout rebuilds only on tier / corner transitions.
    assert!(meridian_toolkit::App::update_changed(
        &mut app,
        Message::WindowChanged(WindowGeometry::new(380.0, 440.0))
    ));
    assert!(app.layout.compact_width);
    assert!(app.layout.short_height);
    assert!(!meridian_toolkit::App::update_changed(
        &mut app,
        Message::WindowChanged(WindowGeometry::new(390.0, 460.0))
    ));
    assert!(meridian_toolkit::App::update_changed(
        &mut app,
        Message::WindowChanged(WindowGeometry::new(900.0, 620.0))
    ));
    assert!(!app.layout.compact_width);
    assert!(!app.layout.short_height);

    // Seeking updates live MPRIS position without waiting for a metadata change.
    app.apply(Message::CollectedPaths {
        paths: vec![track],
        replace: true,
    });
    app.seek_to(Duration::from_secs(3));
    assert_eq!(app.mpris.position_us(), 3_000_000);
}

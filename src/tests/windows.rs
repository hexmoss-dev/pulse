use std::time::Duration;

use meridian_toolkit::{
    CheckState, DragData, DropData, DropEvent, DropPhase, WindowGeometry, WindowState,
};

use super::{docked_playlist, new_driver, new_driver_sized, queued_ids, write_wav};
use crate::{
    DEFAULT_WINDOW_SIZE, DropState, MIN_WINDOW_WIDTH, Message, Pulse,
    config::OpenMode,
    global_shortcuts::{GlobalShortcutsEvent, GlobalShortcutsStatus},
    metadata::TrackMeta,
    queue, ui,
};

const PLAYLIST_WINDOW: &str = "playlist";

fn window_height(driver: &meridian_toolkit::testing::AppDriver<Pulse>) -> f32 {
    driver.window_size().expect("main window open").1
}

fn compact_height(driver: &meridian_toolkit::testing::AppDriver<Pulse>) -> f32 {
    driver.with(Pulse::compact_height).expect("deck laid out") as f32
}

#[test]
fn main_window_fits_the_deck_while_hidden_and_switches_to_fixed_docked_height() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-compact.wav", 2);
    let mut driver = new_driver_sized(dir.path(), 360.0, 900.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track deck laid out", |d| {
        d.with(|p| p.queue.len() == 1) && (window_height(d) - compact_height(d)).abs() <= 1.0
    });
    assert!(window_height(&driver) < 900.0);
    assert!(!driver.shows("Track Actions"));

    driver.press("Show Playlist");
    assert!(driver.with(Pulse::playlist_docked));
    assert!(driver.shows("Track Actions"), "{:?}", driver.texts());
    assert!((window_height(&driver) - 720.0).abs() <= 1.0);

    driver.press("Hide Playlist");
    assert!((window_height(&driver) - compact_height(&driver)).abs() <= 1.0);

    driver.shortcut("F8");
    assert!((window_height(&driver) - 720.0).abs() <= 1.0);
}

#[test]
fn empty_deck_stays_compact_when_the_docked_playlist_opens() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.settle();
    let hidden_deck = driver.with(|p| p.deck_height).expect("empty deck measured");

    driver.press("Show Playlist");
    driver.settle();
    assert!(driver.with(Pulse::playlist_docked));
    assert!((window_height(&driver) - 720.0).abs() <= 1.0);
    let deck = driver.with(|p| p.test_places["deck"]);
    let hairline = driver.with(|p| p.test_places["hairline"]);
    let gap = hairline.y - (deck.y + deck.height);
    assert!(
        (deck.height - hidden_deck).abs() <= 1.0 && gap.abs() <= 1.0,
        "empty deck left {gap} px of blank space above the hairline: deck={deck:?}, hairline={hairline:?}, hidden={hidden_deck}"
    );
}

#[test]
fn transport_and_volume_wrap_below_420_px_and_sit_side_by_side_above() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-wrap.wav", 2);
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("controls placed", |d| {
        d.with(|p| p.test_places.contains_key("transport") && p.test_places.contains_key("volume"))
    });

    // Tiled widths let the deck span wider than the fixed 360 px floating width.
    let tiled = WindowState::default().tiled(true);
    driver.set_window_state(tiled);
    for width in [360.0_f32, 400.0, 419.0] {
        driver.send(Message::WindowChanged(
            WindowGeometry::new(width, 720.0).state(tiled),
        ));
        driver.resize(width, 720.0);
        driver.settle();
        let transport = driver.with(|p| p.test_places["transport"]);
        let volume = driver.with(|p| p.test_places["volume"]);
        assert!(
            volume.y >= transport.y + transport.height - 1.0,
            "volume should stack under transport at {width}px: {transport:?} {volume:?} {:?}",
            driver.window_size()
        );
        assert!(
            transport.x >= 0.0 && transport.x + transport.width <= width,
            "transport clipped at {width}px: {transport:?}"
        );
    }
    for width in [420.0_f32, 480.0, 900.0] {
        driver.send(Message::WindowChanged(
            WindowGeometry::new(width, 720.0).state(tiled),
        ));
        driver.resize(width, 720.0);
        driver.settle();
        let transport = driver.with(|p| p.test_places["transport"]);
        let volume = driver.with(|p| p.test_places["volume"]);
        assert!(
            volume.x >= transport.x + transport.width,
            "volume should follow transport at {width}px: {transport:?} {volume:?}"
        );
        assert!(
            volume.x + volume.width <= width,
            "volume clipped at {width}px: {volume:?}"
        );
    }
}

#[test]
fn waveform_spans_the_deck_for_short_and_long_titles() {
    let dir = tempfile::tempdir().unwrap();
    let short = write_wav(dir.path(), "Hi.wav", 2);
    let long = write_wav(
        dir.path(),
        "Symphony No 9 in D Minor Op 125 Movement IV Presto Allegro Assai Remastered.wav",
        2,
    );
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![short, long],
        replace: true,
    });
    driver.run_until("waveform placed", |d| {
        d.with(|p| p.queue.len() == 2 && p.test_places.contains_key("waveform"))
    });
    let short_width = driver.with(|p| p.test_places["waveform"].width);
    driver.press("Next Track");
    driver.settle();
    let long_width = driver.with(|p| p.test_places["waveform"].width);
    assert!((short_width - long_width).abs() <= 1.0);
    assert!(
        (short_width - (360.0 - 32.0)).abs() <= 1.0,
        "waveform should span the deck between its 16 px sides, got {short_width}"
    );
}

#[test]
fn detach_opens_the_playlist_window_and_closing_it_docks_the_playlist_again() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = docked_playlist(dir.path(), 3);
    assert_eq!(driver.window_count(), 1);
    assert!((window_height(&driver) - 720.0).abs() <= 1.0);

    driver.press("Detach Playlist");
    assert!(driver.with(|p| p.playlist_detached && p.playlist_visible));
    assert_eq!(driver.window_count(), 2);
    assert_eq!(driver.surface_size(PLAYLIST_WINDOW), Some((400.0, 600.0)));
    assert!(!driver.shows("Detach Playlist"));
    assert!(driver.shows("Attach Playlist"));
    assert!(driver.shows("Track Actions"));
    assert!(driver.shows("3 tracks"), "{:?}", driver.texts());
    assert!((window_height(&driver) - compact_height(&driver)).abs() <= 1.0);

    // Closing the detached window (its close button and Ctrl+W tell its
    // on_close) docks the playlist and restores the main window's height.
    driver.focus("Attach Playlist");
    driver.shortcut("<Control>w");
    assert!(!driver.with(|p| p.playlist_detached));
    assert!(driver.with(|p| p.playlist_visible));
    assert_eq!(driver.window_count(), 1);
    assert!((window_height(&driver) - 720.0).abs() <= 1.0);
    assert!(!driver.quit_requested());

    driver.send(Message::TogglePlaylistDetached);
    assert_eq!(driver.window_count(), 2);
    driver.press("Attach Playlist");
    assert_eq!(driver.window_count(), 1);
    assert!(driver.with(Pulse::playlist_docked));
    assert!(driver.shows("Detach Playlist"));

    // F8 hides the detached window and shows it again.
    driver.send(Message::TogglePlaylistDetached);
    driver.shortcut("F8");
    assert_eq!(driver.window_count(), 1);
    driver.shortcut("F8");
    assert_eq!(driver.window_count(), 2);
}

fn carried_playlist(phase: DropPhase) -> DropEvent {
    DropEvent::new(DragData::Internal(ui::PLAYLIST_DRAG.to_owned()), phase)
}

#[test]
fn header_dragged_off_detaches_and_dropped_back_on_the_main_window_attaches() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = docked_playlist(dir.path(), 2);
    let dropped = || {
        carried_playlist(DropPhase::Dropped(DropData::Internal(
            ui::PLAYLIST_DRAG.to_owned(),
        )))
    };

    // While docked, the main window does not take its own header back.
    assert!(ui::dropped_on_player(carried_playlist(DropPhase::Over), false).is_none());

    driver.send(Message::DetachCarried);
    assert!(driver.with(|p| p.playlist_detached));
    assert_eq!(driver.window_count(), 2);

    // The detached window does not take its own header.
    assert!(ui::dropped_on_playlist(dropped()).is_none());

    let over = ui::dropped_on_player(carried_playlist(DropPhase::Over), true)
        .expect("main window takes the detached header");
    assert!(matches!(
        over,
        Message::DropHover(DropState::HoveringPlayer)
    ));
    driver.send(over);
    assert_eq!(driver.with(|p| p.drop_state), DropState::HoveringPlayer);

    let attach = ui::dropped_on_player(dropped(), true).expect("drop attaches");
    assert!(matches!(attach, Message::AttachDropped));
    driver.send(attach);
    assert!(driver.with(Pulse::playlist_docked));
    assert_eq!(driver.with(|p| p.drop_state), DropState::Idle);
    assert_eq!(driver.window_count(), 1);
}

#[test]
fn ctrl_q_in_the_playlist_window_and_closing_the_main_window_quit_and_save_state() {
    let dir = tempfile::tempdir().unwrap();
    let state_file = dir.path().join("state.json");
    {
        let (mut driver, _ids) = docked_playlist(dir.path(), 2);
        driver.press("Detach Playlist");
        driver.focus("Attach Playlist");
        driver.shortcut("<Control>q");
        assert!(driver.quit_requested());
        assert_eq!(driver.window_count(), 0);
    }
    let saved = queue::load_state(&state_file).expect("state saved on quit");
    assert_eq!(saved.paths.len(), 2);
    assert!(saved.playlist_visible && saved.playlist_detached);

    // Closing the main window promotes the detached playlist into standalone mode;
    // closing that remaining playlist window then saves state and quits.
    let mut driver = new_driver(dir.path());
    assert_eq!(driver.window_count(), 2);
    driver.shortcut("<Control>w");
    assert!(!driver.quit_requested());
    assert_eq!(driver.window_count(), 1);
    assert!(driver.with(Pulse::playlist_standalone));

    driver.shortcut("<Control>w");
    assert!(driver.quit_requested());
    assert_eq!(driver.window_count(), 0);
    let saved = queue::load_state(&state_file).expect("state saved on close");
    assert!(saved.playlist_detached);
}

#[test]
fn preferences_set_open_mode_keep_in_background_and_global_shortcuts() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver(dir.path());
    driver.press("Window Menu");
    driver.press("Preferences");
    assert!(driver.with(|p| p.preferences_open));
    assert_eq!(driver.window_count(), 2);
    assert!(driver.shows("Default Action"), "{:?}", driver.texts());
    assert!(
        driver.shows("Open files from other apps without bringing the window forward"),
        "{:?}",
        driver.texts()
    );

    driver.press("Keep in Background");
    assert!(driver.with(|p| p.config.keep_in_background));
    assert_eq!(driver.keep_in_background(), Some(true));

    driver.press("Default Action");
    driver.press("Add to Playlist");
    assert_eq!(driver.with(|p| p.config.open_mode), OpenMode::Append);

    assert_eq!(
        driver.with(|p| p.global_shortcuts_state.status),
        GlobalShortcutsStatus::Connecting
    );
    assert!(driver.shows("Checking for global shortcut support…"));
    assert!(!driver.shows("Configure Global Shortcuts"));

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Ready {
        can_configure: true,
        shortcuts: Vec::new(),
    }));
    assert!(driver.shows("Control playback with keys that work in every app."));
    driver.press("Configure Global Shortcuts");

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Ready {
        can_configure: false,
        shortcuts: Vec::new(),
    }));
    assert!(!driver.shows("Configure Global Shortcuts"));
    assert!(!driver.shows("Try Again"));
    assert!(driver.shows("Keys for playback are set in system settings."));

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    assert!(driver.shows("Configure Global Shortcuts"));
    assert!(driver.shows("Try Again"));

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: false,
    }));
    assert!(!driver.shows("Configure Global Shortcuts"));
    assert!(driver.shows("Try Again"));

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Unavailable));
    assert!(!driver.shows("Configure Global Shortcuts"));
    assert!(!driver.shows("Try Again"));
    assert!(driver.shows("Global shortcuts are not available on this system."));

    driver.focus("Keep in Background");
    driver.shortcut("Escape");
    assert!(!driver.with(|p| p.preferences_open));
    assert_eq!(driver.window_count(), 1);
    assert!(!driver.shows("Default Action"));
}

#[test]
fn files_dropped_on_either_window_follow_open_mode() {
    let dir = tempfile::tempdir().unwrap();
    let uri = |name: &str| {
        let path = write_wav(dir.path(), name, 1);
        meridian_desktop::exec::uri_of_path(&path)
    };
    let (a, b, c) = (uri("a.wav"), uri("b.wav"), uri("c.wav"));
    let mut driver = new_driver(dir.path());

    driver.drop_files("Audio Player", &[&a]);
    driver.run_until("dropped on the main window", |d| {
        d.with(|p| p.queue.len() == 1)
    });
    assert_eq!(driver.with(|p| p.drop_state), DropState::Idle);

    driver.send(Message::SetOpenMode(OpenMode::Append));
    driver.send(Message::SetPlaylistDetached(true));
    assert_eq!(driver.window_count(), 2);
    driver.drop_files("Playlist", &[&b]);
    driver.run_until("dropped on the playlist window", |d| {
        d.with(|p| p.queue.len() == 2)
    });

    driver.drop_files("Audio Player", &[&c]);
    driver.run_until("appended on the main window", |d| {
        d.with(|p| p.queue.len() == 3)
    });

    driver.send(Message::SetOpenMode(OpenMode::Replace));
    driver.drop_files("Playlist", &[&a]);
    driver.run_until("replace confirm shown", |d| d.shows("Replace Playlist?"));
    assert_eq!(queued_ids(&driver).len(), 3);
    driver.press("Cancel");
    assert_eq!(queued_ids(&driver).len(), 3);

    driver.drop_files("Playlist", &[&a]);
    driver.run_until("replace confirm shown again", |d| {
        d.shows("Replace Playlist?")
    });
    driver.press("Replace");
    driver.run_until("replaced from the playlist window", |d| {
        queued_ids(d).len() == 1
    });
}

#[test]
fn detached_playlist_shows_drop_halo_on_file_hover() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = docked_playlist(dir.path(), 2);
    driver.press("Detach Playlist");
    let over = ui::dropped_on_playlist(DropEvent::new(DragData::Files, DropPhase::Over))
        .expect("detached playlist accepts file hover");
    assert!(matches!(
        over,
        Message::DropHover(DropState::HoveringPlaylist)
    ));
    driver.send(over);
    assert_eq!(driver.with(|p| p.drop_state), DropState::HoveringPlaylist);
    let left = ui::dropped_on_playlist(DropEvent::new(DragData::Files, DropPhase::Left))
        .expect("detached playlist clears hover on leave");
    driver.send(left);
    assert_eq!(driver.with(|p| p.drop_state), DropState::Idle);
}

#[test]
fn narrow_window_show_and_hide_playlist_expands_and_restores_stacked_compact_height() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-narrow.wav", 2);
    let mut driver = new_driver_sized(dir.path(), 360.0, 640.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("stacked compact height reached", |d| {
        d.with(|p| p.queue.len() == 1) && (window_height(d) - compact_height(d)).abs() <= 1.0
    });
    let stacked_compact = compact_height(&driver);

    driver.shortcut("F8");
    driver.settle();
    assert!(driver.with(Pulse::playlist_docked));
    assert!(
        window_height(&driver) > stacked_compact + 100.0,
        "narrow Show Playlist must expand above compact height ({stacked_compact}), got {}",
        window_height(&driver)
    );

    driver.shortcut("F8");
    driver.settle();
    assert!((window_height(&driver) - stacked_compact).abs() <= 1.0);
}

#[test]
fn maximized_and_tiled_windows_omit_max_height_and_preserve_expanded_height() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = docked_playlist(dir.path(), 3);
    let compact = driver.with(Pulse::compact_height).expect("deck measured");
    driver.send(Message::SetExpandedHeight(620));
    assert_eq!(driver.with(|p| p.expanded_height), Some(620));

    // Maximized window omits max_height, lowers min_height to deck height, and preserves expanded_height.
    let maximized = WindowState::default().maximized(true);
    driver.send(Message::WindowChanged(
        WindowGeometry::new(1262.0, 782.0).state(maximized),
    ));
    assert!(driver.with(|p| p.window_constrained));
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (MIN_WINDOW_WIDTH, compact)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, 0)
    );
    assert_eq!(driver.with(|p| p.expanded_height), Some(620));
    driver.shortcut("F8");
    assert!(!driver.with(Pulse::playlist_docked));
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (MIN_WINDOW_WIDTH, compact)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, 0)
    );
    assert_eq!(driver.with(|p| p.expanded_height), Some(620));

    // Unmaximizing while playlist is hidden snaps back to 360 px wide at compact height.
    driver.send(Message::WindowChanged(
        WindowGeometry::new(360.0, 620.0).state(WindowState::default()),
    ));
    driver.settle();
    assert!(!driver.with(|p| p.window_constrained));
    let (width, height) = driver.window_size().expect("main window open");
    assert!(
        (width - 360.0).abs() <= 1.0,
        "expected width 360, got {width}"
    );
    assert!((height - compact_height(&driver)).abs() <= 1.0);
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (DEFAULT_WINDOW_SIZE.0, compact)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, compact)
    );

    // Tiled window also suppresses max_height and keeps min_height at the deck floor.
    driver.shortcut("F8");
    let tiled = WindowState::default().tiled(true);
    driver.send(Message::WindowChanged(
        WindowGeometry::new(640.0, 780.0).state(tiled),
    ));
    assert!(driver.with(|p| p.window_constrained));
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (MIN_WINDOW_WIDTH, compact)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, 0)
    );
    driver.shortcut("F8");
    assert_eq!(driver.with(|p| p.expanded_height), Some(620));
}

#[test]
fn docked_startup_with_stale_compact_initial_height_expands_to_fixed_height() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-saved.wav", 2);
    let state_file = dir.path().join("state.json");
    queue::save_state(
        &state_file,
        &queue::PersistedState {
            paths: vec![track],
            current: Some(0),
            playlist_visible: true,
            playlist_detached: false,
            expanded_height: Some(680),
            ..queue::PersistedState::default()
        },
    );
    let mut driver = new_driver_sized(dir.path(), 360.0, 300.0);
    driver.settle();
    driver.send(Message::WindowChanged(WindowGeometry::new(360.0, 300.0)));
    driver.settle();
    assert_eq!(driver.with(|p| p.expanded_height), Some(680));
    assert!(
        (window_height(&driver) - 720.0).abs() <= 1.0,
        "docked startup should rescue stale compact height to 720, got {}",
        window_height(&driver)
    );
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
    );
}

#[test]
fn unmaximizing_after_showing_playlist_while_maximized_expands_from_compact_height() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-unmax.wav", 2);
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("compact deck laid out", |d| {
        d.with(|p| p.queue.len() == 1) && (window_height(d) - compact_height(d)).abs() <= 1.0
    });
    let compact = compact_height(&driver);

    let maximized = WindowState::default().maximized(true);
    driver.set_window_state(maximized);
    driver.resize(1262.0, 782.0);
    assert!(driver.with(|p| p.window_constrained));

    driver.shortcut("F8");
    assert!(driver.with(Pulse::playlist_docked));

    driver.resize(360.0, compact);
    driver.set_window_state(WindowState::default());
    driver.settle();
    let (width, height) = driver.window_size().expect("main window open");
    assert!(
        (width - 360.0).abs() <= 1.0,
        "expected width 360, got {width}"
    );
    assert!(
        (height - 720.0).abs() <= 1.0,
        "unmaximizing docked playlist from compact floating height should expand to 720, got {height}"
    );
}

#[test]
fn main_window_locks_size_in_compact_and_docked_modes() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-bounds.wav", 2);
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("compact deck laid out", |d| {
        d.with(|p| p.queue.len() == 1) && (window_height(d) - compact_height(d)).abs() <= 1.0
    });
    let compact = driver.with(Pulse::compact_height).expect("deck measured");
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (DEFAULT_WINDOW_SIZE.0, compact)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, compact)
    );

    // Compact mode locks width to 360 px and height to deck height in both directions.
    driver.sender().resize(900, 900);
    driver.settle();
    assert_eq!(driver.window_size(), Some((360.0, compact as f32)));
    driver.sender().resize(200, 100);
    driver.settle();
    assert_eq!(driver.window_size(), Some((360.0, compact as f32)));

    // Docked mode locks min and max identically at 360x720 so neither resize nor maximize works.
    driver.press("Show Playlist");
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
    );
    driver.sender().resize(900, 900);
    driver.settle();
    assert_eq!(driver.window_size(), Some((360.0, 720.0)));
    driver.sender().resize(360, 620);
    driver.settle();
    assert_eq!(driver.window_size(), Some((360.0, 720.0)));
    driver.sender().resize(200, 100);
    driver.settle();
    assert_eq!(driver.window_size(), Some((360.0, 720.0)));

    // Persisted or explicit expanded_height values above 720 px clamp to 720 px.
    driver.send(Message::SetExpandedHeight(960));
    assert_eq!(driver.with(|p| p.expanded_height), Some(720));

    // Untiling from a wide tiled geometry restores the fixed 360x720 docked size.
    let tiled = WindowState::default().tiled(true);
    driver.send(Message::WindowChanged(
        WindowGeometry::new(640.0, 840.0).state(tiled),
    ));
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (MIN_WINDOW_WIDTH, compact)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, 0)
    );
    driver.send(Message::WindowChanged(
        WindowGeometry::new(640.0, 840.0).state(WindowState::default()),
    ));
    driver.settle();
    assert_eq!(driver.window_size(), Some((360.0, 720.0)));
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
    );
}

#[test]
fn detached_playlist_window_remains_resizable_and_maximizable() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = docked_playlist(dir.path(), 2);
    let compact = driver.with(Pulse::compact_height).expect("deck measured");

    driver.press("Detach Playlist");
    assert_eq!(driver.window_count(), 2);
    assert_eq!(driver.window_size(), Some((360.0, compact as f32)));
    assert_eq!(
        driver.with(Pulse::main_window_min_size),
        (DEFAULT_WINDOW_SIZE.0, compact)
    );
    assert_eq!(
        driver.with(Pulse::main_window_max_size),
        (DEFAULT_WINDOW_SIZE.0, compact)
    );
    assert_eq!(driver.surface_size(PLAYLIST_WINDOW), Some((400.0, 600.0)));

    // Detached playlist window has unbounded max_size (0, 0) and a 360x280 minimum.
    driver.sender().resize_window(PLAYLIST_WINDOW, 2560, 1440);
    driver.settle();
    assert_eq!(driver.surface_size(PLAYLIST_WINDOW), Some((2560.0, 1440.0)));

    driver.sender().resize_window(PLAYLIST_WINDOW, 520, 680);
    driver.settle();
    assert_eq!(driver.surface_size(PLAYLIST_WINDOW), Some((520.0, 680.0)));

    driver.sender().resize_window(PLAYLIST_WINDOW, 200, 100);
    driver.settle();
    assert_eq!(driver.surface_size(PLAYLIST_WINDOW), Some((360.0, 280.0)));
}

fn assert_steady_deck(
    driver: &meridian_toolkit::testing::AppDriver<Pulse>,
    deck_before: f32,
    window_before: (f32, f32),
    resizes_before: usize,
) {
    let deck_after = driver.with(|p| p.deck_height).expect("deck measured");
    assert_eq!(
        deck_after.to_bits(),
        deck_before.to_bits(),
        "deck height changed from {deck_before} to {deck_after}"
    );
    assert_eq!(
        driver.with(|p| p.test_resize_count.get()),
        resizes_before,
        "unexpected Sender::resize call"
    );
    assert_eq!(driver.window_size(), Some(window_before));
}

fn assert_toggle_stop_after(
    driver: &mut meridian_toolkit::testing::AppDriver<Pulse>,
    expected_armed: bool,
    deck_before: f32,
    window_before: (f32, f32),
    resizes_before: usize,
) {
    let texts_before = driver.texts();
    driver.with(|p| {
        p.test_now_playing_built.set(0);
        p.test_controls_built.set(0);
    });
    driver.press("Stop After Current Track");
    let expected_check = if expected_armed {
        CheckState::Checked
    } else {
        CheckState::Unchecked
    };
    assert_eq!(driver.with(|p| p.stop_after_current), expected_armed);
    assert_eq!(
        driver.check_state("Stop After Current Track"),
        Some(expected_check)
    );
    assert!(!driver.shows("Stops After This Track"));
    assert_eq!(driver.texts(), texts_before);
    assert_eq!(driver.with(|p| p.test_now_playing_built.get()), 0);
    assert_eq!(driver.with(|p| p.test_controls_built.get()), 1);
    assert_steady_deck(driver, deck_before, window_before, resizes_before);
}

#[test]
fn stop_after_current_toggles_button_state_without_label_or_resize() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-steady.wav", 2);
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![track.clone()],
        replace: true,
    });
    driver.run_until("compact track deck laid out", |d| {
        d.with(|p| p.queue.len() == 1 && p.test_places.contains_key("now-playing"))
            && (window_height(d) - compact_height(d)).abs() <= 1.0
    });

    let deck_before = driver.with(|p| p.deck_height).expect("deck measured");
    let window_before = driver.window_size().expect("main window open");
    let resizes_before = driver.with(|p| p.test_resize_count.get());
    assert!((driver.with(|p| p.test_places["now-playing"].height) - 60.0).abs() <= 0.5);
    assert_eq!(
        driver.check_state("Stop After Current Track"),
        Some(CheckState::Unchecked)
    );
    assert!(!driver.shows("Stops After This Track"));

    assert_toggle_stop_after(
        &mut driver,
        true,
        deck_before,
        window_before,
        resizes_before,
    );
    assert!((driver.with(|p| p.test_places["now-playing"].height) - 60.0).abs() <= 0.5);

    let id = driver.with(|p| p.queue.items()[0].id);
    driver.send(Message::MetaBatch(vec![(
        id,
        track,
        TrackMeta {
            title: "Symphony No 9 in D Minor Op 125 Movement IV Presto Allegro Assai".to_owned(),
            artist: Some("Philharmonic Orchestra of Very Long Names".to_owned()),
            album: Some("Complete Live Remastered Anthology".to_owned()),
            duration: Some(Duration::from_secs(2)),
            cover: None,
        },
    )]));
    assert_steady_deck(&driver, deck_before, window_before, resizes_before);

    assert_toggle_stop_after(
        &mut driver,
        false,
        deck_before,
        window_before,
        resizes_before,
    );
}

#[test]
fn audio_graph_uses_compact_spectrum_and_waveform_heights() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-timeline.wav", 4);
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("audio graph and waveform ready", |d| {
        d.with(|p| {
            p.queue.len() == 1
                && p.current_waveform_bins().is_some()
                && p.test_places.contains_key("spectrum")
                && p.test_places.contains_key("waveform")
                && p.test_places.contains_key("audio-graph")
        })
    });

    let spectrum = driver.with(|p| p.test_places["spectrum"]);
    let waveform = driver.with(|p| p.test_places["waveform"]);
    let graph = driver.with(|p| p.test_places["audio-graph"]);
    assert!(
        (spectrum.height - 24.0).abs() <= 0.5,
        "expected 24 px spectrum height, got {}",
        spectrum.height
    );
    assert!(
        (waveform.height - 28.0).abs() <= 0.5,
        "expected 28 px waveform height, got {}",
        waveform.height
    );
    let gap = waveform.y - (spectrum.y + spectrum.height);
    assert!(
        (gap - 4.0).abs() <= 0.5,
        "expected 4 px spacing between spectrum and waveform, got {gap}"
    );
    assert!(
        graph.height <= 84.0,
        "expected compact audio graph <= 84 px, got {}",
        graph.height
    );

    // Compact 28 px waveform remains directly scrubbable by pointer.
    driver.press("Pause");
    driver.click_at(
        waveform.x + waveform.width / 2.0,
        waveform.y + waveform.height / 2.0,
    );
    assert_eq!(driver.with(|p| p.last_position), Duration::from_secs(2));
}

#[test]
fn preferences_displays_global_shortcut_bindings_and_updates_on_change() {
    use crate::global_shortcuts::{BoundShortcut, ShortcutAction};

    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver(dir.path());
    driver.press("Window Menu");
    driver.press("Preferences");

    let initial: Vec<BoundShortcut> = ShortcutAction::ALL
        .into_iter()
        .map(|action| BoundShortcut {
            action,
            description: action.description(),
            trigger_description: String::new(),
        })
        .collect();
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Ready {
        can_configure: true,
        shortcuts: initial,
    }));
    assert!(driver.shows("Previous Track"), "{:?}", driver.texts());
    assert!(driver.shows("Play / Restart"), "{:?}", driver.texts());
    assert!(driver.shows("Pause / Unpause"), "{:?}", driver.texts());
    assert!(driver.shows("Stop"), "{:?}", driver.texts());
    assert!(driver.shows("Next Track"), "{:?}", driver.texts());
    assert!(driver.shows("Not Set"), "{:?}", driver.texts());

    driver.send(Message::GlobalShortcuts(
        GlobalShortcutsEvent::ShortcutsChanged(vec![
            BoundShortcut {
                action: ShortcutAction::Play,
                description: ShortcutAction::Play.description(),
                trigger_description: "Ctrl+Alt+P".to_owned(),
            },
            BoundShortcut {
                action: ShortcutAction::Pause,
                description: ShortcutAction::Pause.description(),
                trigger_description: "Ctrl+Alt+Space".to_owned(),
            },
        ]),
    ));
    assert!(driver.shows("Ctrl+Alt+P"), "{:?}", driver.texts());
    assert!(driver.shows("Ctrl+Alt+Space"), "{:?}", driver.texts());
}

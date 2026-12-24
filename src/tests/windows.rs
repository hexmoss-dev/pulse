use meridian_toolkit::{DragData, DropData, DropEvent, DropPhase};

use super::{docked_playlist, new_driver, new_driver_sized, queued_ids, write_wav};
use crate::{
    DropState, Message, Pulse,
    config::OpenMode,
    global_shortcuts::{GlobalShortcutsEvent, GlobalShortcutsStatus},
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
fn main_window_fits_the_deck_while_hidden_and_restores_the_playlist_height() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-compact.wav", 2);
    let mut driver = new_driver_sized(dir.path(), 480.0, 900.0);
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

    driver.resize(480.0, 800.0);
    assert_eq!(driver.with(|p| p.expanded_height), Some(800));

    driver.press("Hide Playlist");
    assert!((window_height(&driver) - compact_height(&driver)).abs() <= 1.0);
    assert_eq!(driver.with(|p| p.expanded_height), Some(800));

    driver.shortcut("F8");
    assert!((window_height(&driver) - 800.0).abs() <= 1.0);
}

#[test]
fn empty_deck_stays_compact_when_the_docked_playlist_opens() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver_sized(dir.path(), 480.0, 720.0);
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
    let mut driver = new_driver_sized(dir.path(), 480.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("controls placed", |d| {
        d.with(|p| p.test_places.contains_key("transport") && p.test_places.contains_key("volume"))
    });

    for width in [360.0_f32, 400.0, 419.0] {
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
    let mut driver = new_driver_sized(dir.path(), 600.0, 720.0);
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
        (short_width - (600.0 - 32.0)).abs() <= 1.0,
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
    assert!(matches!(over, Message::DropHover(true)));
    driver.send(over);
    assert_eq!(driver.with(|p| p.drop_state), DropState::Hovering);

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

    // Closing the main window closes the detached one with it.
    let mut driver = new_driver(dir.path());
    assert_eq!(driver.window_count(), 2);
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
        portal_version: 2,
        shortcuts: Vec::new(),
    }));
    assert!(driver.shows("Control playback with keys that work in every app."));
    driver.press("Configure Global Shortcuts");

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Ready {
        portal_version: 1,
        shortcuts: Vec::new(),
    }));
    assert!(!driver.shows("Configure Global Shortcuts"));
    assert!(driver.shows("Keys for playback are set in system settings."));

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Unavailable));
    assert!(!driver.shows("Configure Global Shortcuts"));
    assert!(driver.shows("Global shortcuts are not available on this system."));

    driver.shortcut("Escape");
    assert!(!driver.with(|p| p.preferences_open));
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
    driver.run_until("replaced from the playlist window", |d| {
        queued_ids(d).len() == 1
    });
}

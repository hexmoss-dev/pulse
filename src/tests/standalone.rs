use std::{path::Path, time::Duration};

use meridian_toolkit::{testing::AppDriver, toolbar_height, tray::TrayEvent};

use super::{new_driver_sized, queued_ids, write_wav};
use crate::{
    DEFAULT_WINDOW_SIZE, Message, OpenOrigin, Pulse, mpris::MprisCommand, ui::STANDALONE_WIDE_WIDTH,
};

const PLAYLIST_WINDOW: &str = "playlist";

fn standalone_driver(dir: &Path, count: usize, secs: usize) -> (AppDriver<Pulse>, Vec<u64>) {
    let tracks: Vec<_> = (1..=count)
        .map(|i| write_wav(dir, &format!("{i:02}-song.wav"), secs))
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
    driver.press("Detach Playlist");
    assert_eq!(driver.window_count(), 2);
    driver.send(Message::CloseRequested);
    assert_eq!(driver.window_count(), 1);
    assert!(driver.with(Pulse::playlist_standalone));
    let ids = queued_ids(&driver);
    (driver, ids)
}

#[test]
fn closing_main_window_while_detached_promotes_standalone_and_attach_restores_docked_mini() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_wav(dir.path(), "01-alpha.wav", 2);
    let second = write_wav(dir.path(), "02-beta.wav", 2);
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![first, second],
        replace: true,
    });
    driver.run_until("tracks queued", |d| d.with(|p| p.queue.len() == 2));
    driver.shortcut("F8");
    driver.press("Detach Playlist");
    assert_eq!(driver.window_count(), 2);

    // Closing the main mini window hides it and promotes the playlist window to standalone mode.
    driver.focus("Pause");
    driver.shortcut("<Control>w");
    assert!(!driver.quit_requested());
    assert_eq!(driver.window_count(), 1);
    assert!(!driver.with(Pulse::main_window_shown));
    assert!(driver.with(Pulse::playlist_standalone));
    assert_eq!(driver.surface_size(PLAYLIST_WINDOW), Some((400.0, 600.0)));
    assert!(driver.with(Pulse::is_playing));
    assert!(driver.with(|p| p.spectrum_handle.values().iter().all(|&v| v == 0.0)));
    assert!(driver.with(|p| p.spectrum_timer.is_some()));

    // Clicking Attach Playlist closes the standalone window and reopens fixed 360x720 docked mini.
    driver.press("Attach Playlist");
    assert_eq!(driver.window_count(), 1);
    assert!(driver.with(Pulse::main_window_shown));
    assert!(driver.with(Pulse::playlist_docked));
    assert!(!driver.with(|p| p.playlist_detached));
    assert_eq!(driver.surface_size(PLAYLIST_WINDOW), None);
    assert_eq!(driver.window_size(), Some((360.0, 720.0)));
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

    // Detach/attach shortcut (<Control><Shift>d) also round-trips through standalone mode.
    driver.shortcut("<Control><Shift>d");
    assert_eq!(driver.window_count(), 2);
    driver.send(Message::CloseRequested);
    assert!(driver.with(Pulse::playlist_standalone));
    driver.shortcut("<Control><Shift>d");
    assert_eq!(driver.window_count(), 1);
    assert!(driver.with(Pulse::playlist_docked));
    assert_eq!(driver.window_size(), Some((360.0, 720.0)));
}

#[test]
fn narrow_standalone_shows_bottom_controls_scrubs_and_coordinates_selection_pill() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = standalone_driver(dir.path(), 3, 4);

    // Default 400x600 (< 680 px) shows the floating glass bottom controls and timeline pill.
    assert!(driver.shows("Playback controls"));
    assert!(driver.shows("Seek position"));
    let pill = driver.with(|p| p.test_places["standalone-bottom-pill"]);
    assert!(
        pill.x >= 0.0 && pill.x + pill.width <= 400.0 && pill.y + pill.height <= 600.0,
        "narrow bottom pill {pill:?} overflowed 400x600 window"
    );
    assert!(!driver.with(|p| p.test_places.contains_key("standalone-toolbar-timeline")));

    // Transport buttons and timeline scrubbing drive playback in narrow standalone mode.
    driver.press("Pause");
    assert!(!driver.with(Pulse::is_playing));
    driver.press("Play");
    assert!(driver.with(Pulse::is_playing));
    driver.press("Next Track");
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    driver.press("Previous Track");
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));

    driver.set_value("Seek position", 50.0);
    assert_eq!(driver.with(|p| p.last_position), Duration::from_secs(2));

    // Select Tracks pill cleanly replaces the bottom player pill and restores it on Done.
    driver.press("Select Tracks");
    assert!(driver.shows("Done"));
    assert!(driver.shows("0 Selected"));
    assert!(!driver.shows("Playback controls"));
    driver.press("Done");
    assert!(!driver.shows("Done"));
    assert!(driver.shows("Playback controls"));

    // At minimum 360 px width the pill still fits without clipping.
    driver.sender().resize_window(PLAYLIST_WINDOW, 360, 600);
    driver.settle();
    let narrow_pill = driver.with(|p| p.test_places["standalone-bottom-pill"]);
    assert!(
        narrow_pill.x >= 0.0 && narrow_pill.x + narrow_pill.width <= 360.0 + 0.5,
        "bottom pill {narrow_pill:?} clipped at 360 px width"
    );
}

fn narrow_standalone_queue(dir: &Path, count: usize) -> AppDriver<Pulse> {
    let paths: Vec<_> = (1..=count)
        .map(|i| dir.join(format!("{i:02}-track.wav")))
        .collect();
    let mut driver = new_driver_sized(dir, 360.0, 720.0);
    driver.send(Message::CollectedPaths {
        generation: 0,
        paths,
        replace: true,
        origin: OpenOrigin::External,
    });
    driver.run_until("tracks queued", |d| d.with(|p| p.queue.len() == count));
    driver.shortcut("F8");
    driver.press("Detach Playlist");
    driver.send(Message::CloseRequested);
    assert_eq!(driver.surface_size(PLAYLIST_WINDOW), Some((400.0, 600.0)));
    driver
}

#[test]
fn narrow_standalone_last_track_scrolls_clear_above_floating_bottom_pill() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = narrow_standalone_queue(dir.path(), 30);

    let ids = queued_ids(&driver);
    let pill = driver.with(|p| p.test_places["standalone-bottom-pill"]);
    driver.with(|p| p.test_row_places.borrow_mut().clear());
    driver.scroll(10_000.0);
    let last_row = driver
        .with(|p| p.test_row_places.borrow().get(&ids[29]).copied())
        .expect("last track materialized after scrolling to bottom");
    assert!(
        last_row.y + last_row.height <= pill.y + 0.5,
        "last track {last_row:?} stayed obscured behind bottom pill {pill:?}"
    );
}

#[test]
fn narrow_standalone_scroll_clips_below_opaque_header_without_toolbar_band() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = narrow_standalone_queue(dir.path(), 30);

    let header_bg = driver
        .drawn_background_of_key("playlist-window-header")
        .expect("playlist window header must paint an opaque backing");
    assert!(
        header_bg.color[3] >= 0.99,
        "playlist window header backing must be opaque, got alpha {}",
        header_bg.color[3]
    );
    assert!(
        driver
            .drawn_background_of_key("playlist-header-hairline")
            .is_none(),
        "unscrolled playlist header must not paint a scroll hairline"
    );
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "unscrolled playlist must not mount scrolled-header-band"
    );

    driver.scroll(120.0);
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "scrolled playlist with pinned header must not mount toolbar scrolled-header-band"
    );
    let header = driver
        .with(|p| p.test_places.get("playlist-header").copied())
        .expect("playlist-header placed");
    let scroller = driver
        .with(|p| p.test_places.get("playlist-scroller").copied())
        .expect("playlist-scroller placed");
    let header_bottom = header.y + header.height;
    assert!(
        scroller.y >= header_bottom - 0.5,
        "scrolled track viewport {scroller:?} must start strictly below header {header:?}"
    );
    let hairline = driver
        .drawn_background_of_key("playlist-header-hairline")
        .expect("scrolled playlist header must show bottom hairline");
    assert!(
        (hairline.rect.y + hairline.rect.height - header_bottom).abs() <= 1.0,
        "header hairline {:?} must sit on bottom edge of header {header:?}",
        hairline.rect
    );

    driver.scroll(-10_000.0);
    assert!(
        driver
            .drawn_background_of_key("playlist-header-hairline")
            .is_none(),
        "scrolling back to top must hide playlist header hairline"
    );
}

#[test]
fn wide_standalone_places_transport_and_timeline_in_toolbar_without_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = standalone_driver(dir.path(), 3, 4);

    let wide = STANDALONE_WIDE_WIDTH as u32;
    driver.sender().resize_window(PLAYLIST_WINDOW, wide, 600);
    driver.settle();

    // At 680 px breakpoint, transport and scrubbable timeline sit in the floating top toolbar.
    assert!(!driver.shows("Playback controls"));
    assert!(driver.shows("Seek position"));
    assert!(driver.shows("Add Files…"));
    assert!(driver.shows("Select Tracks"));
    assert!(driver.shows("Attach Playlist"));
    assert!(driver.shows("Window Menu"));

    let timeline = driver.with(|p| p.test_places["standalone-toolbar-timeline"]);
    let bar_h = toolbar_height(1.0);
    assert!(
        timeline.y + timeline.height <= bar_h + 2.0
            && timeline.x >= 0.0
            && timeline.x + timeline.width <= STANDALONE_WIDE_WIDTH,
        "wide toolbar timeline {timeline:?} overflowed {wide}px toolbar (height {bar_h})"
    );

    // Transport buttons and scrubbing work directly from the wide toolbar.
    driver.press("Pause");
    assert!(!driver.with(Pulse::is_playing));
    driver.press("Play");
    assert!(driver.with(Pulse::is_playing));
    driver.press("Next Track");
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    driver.press("Previous Track");
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    driver.set_value("Seek position", 50.0);
    assert_eq!(driver.with(|p| p.last_position), Duration::from_secs(2));

    // Select Tracks shows selection count in the header and Done in the action pill.
    driver.press("Select Tracks");
    assert!(driver.shows("0 Selected"));
    assert!(driver.shows("Done"));
    driver.press("Done");

    // Window menu opens Preferences as a standalone transient window.
    driver.press("Window Menu");
    driver.press("Preferences");
    assert!(driver.with(|p| p.preferences_open));
    assert_eq!(driver.window_count(), 2);
    assert!(driver.shows("Keep in Background"));
    driver.focus("Keep in Background");
    driver.shortcut("Escape");
    assert!(!driver.with(|p| p.preferences_open));
    assert_eq!(driver.window_count(), 1);

    // Shrinking 1 px below breakpoint switches back to the narrow bottom pill.
    driver
        .sender()
        .resize_window(PLAYLIST_WINDOW, wide - 1, 600);
    driver.settle();
    assert!(driver.shows("Playback controls"));
}

#[test]
fn standalone_raise_relaunch_tray_focus_playlist_and_last_close_honors_keep_in_background() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = standalone_driver(dir.path(), 2, 2);

    // MPRIS Raise focuses the open standalone playlist window without reopening the mini window.
    driver.send(Message::Mpris(MprisCommand::Raise));
    assert!(driver.raised_window(PLAYLIST_WINDOW));
    assert_eq!(driver.raised_count(), 0);
    assert_eq!(driver.window_count(), 1);
    assert!(!driver.with(Pulse::main_window_shown));

    // Single-instance relaunch and tray click also focus the standalone playlist window.
    driver.send(Message::Activate(None));
    assert_eq!(driver.window_count(), 1);
    assert!(!driver.with(Pulse::main_window_shown));
    driver.send(Message::Tray(TrayEvent::Activate {
        activation_token: Some("tok-standalone".to_owned()),
    }));
    assert_eq!(driver.window_count(), 1);
    assert!(!driver.with(Pulse::main_window_shown));

    // Closing the last visible window with keep-in-background enabled hides it and keeps playing.
    driver.send(Message::SetKeepInBackground(true));
    driver.shortcut("<Control>w");
    assert!(!driver.quit_requested());
    assert_eq!(driver.window_count(), 0);
    assert!(driver.with(Pulse::is_playing));
    assert!(driver.with(|p| p.spectrum_timer.is_none()));

    // Reactivating restores the standalone playlist window without forcing the mini window open.
    driver.send(Message::Activate(None));
    assert_eq!(driver.window_count(), 1);
    assert!(driver.with(Pulse::playlist_standalone));
    assert!(!driver.with(Pulse::main_window_shown));

    // Disabling keep-in-background makes closing the last visible window quit cleanly.
    driver.send(Message::SetKeepInBackground(false));
    driver.shortcut("<Control>w");
    assert!(driver.quit_requested());
    assert_eq!(driver.window_count(), 0);
}

#[test]
fn closing_main_window_alone_honors_keep_in_background_and_tray_restores_it() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-bg.wav", 2);
    let mut driver = new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track playing", |d| d.with(Pulse::is_playing));

    driver.send(Message::SetKeepInBackground(true));
    driver.shortcut("<Control>w");
    assert!(!driver.quit_requested());
    assert_eq!(driver.window_count(), 0);
    assert!(driver.with(Pulse::is_playing));
    assert!(driver.with(|p| p.spectrum_timer.is_none()));

    driver.send(Message::Tray(TrayEvent::Activate {
        activation_token: None,
    }));
    assert_eq!(driver.window_count(), 1);
    assert!(driver.with(Pulse::main_window_shown));
    assert!(driver.with(|p| p.spectrum_timer.is_some()));

    driver.send(Message::SetKeepInBackground(false));
    driver.shortcut("<Control>w");
    assert!(driver.quit_requested());
    assert_eq!(driver.window_count(), 0);
}

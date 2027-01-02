use std::{fs, path::Path, time::Duration};

use meridian_toolkit::{settings::Settings, testing::AppDriver};

use super::{new_driver, write_wav};
use crate::{
    Message, Pulse,
    config::{self, Config, OpenMode},
    engine::EngineEvent,
    global_shortcuts::{
        BoundShortcut, GlobalShortcutsEvent, GlobalShortcutsStatus, ShortcutAction,
    },
    mpris::{MprisCommand, PlaybackStatus},
    queue::RepeatMode,
};

fn new_driver_with_settings(dir: &Path, settings: Settings) -> AppDriver<Pulse> {
    let state_file = dir.join("state.json");
    let cache_dir = dir.join("cache");
    AppDriver::new(move |sender| {
        Pulse::new_for_test_with_settings(sender, settings, state_file, cache_dir)
    })
}

#[test]
fn open_mode_controls_bare_external_drops_and_mpris_while_cli_flags_override() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "01-a.wav", 1);
    let b = write_wav(dir.path(), "02-b.wav", 1);
    let folder = dir.path().join("album");
    fs::create_dir_all(&folder).unwrap();
    let c = write_wav(&folder, "03-c.wav", 1);
    let d = write_wav(dir.path(), "04-d.wav", 1);

    let mut driver = new_driver(dir.path());
    assert_eq!(driver.with(|p| p.config.open_mode), OpenMode::Replace);

    // Default open_mode = replace: bare external open replaces queue.
    driver.send(Message::OpenExternal {
        paths: vec![a.clone()],
        mode: None,
    });
    driver.run_until("a queued", |d| d.with(|p| p.queue.len() == 1));
    driver.send(Message::OpenExternal {
        paths: vec![b.clone()],
        mode: None,
    });
    driver.run_until("b replaced a", |d| {
        d.with(|p| p.queue.len() == 1 && p.queue.items()[0].path == b)
    });

    // Explicit --append overrides open_mode = replace.
    driver.send(Message::OpenExternal {
        paths: vec![a.clone()],
        mode: Some(OpenMode::Append),
    });
    driver.run_until("a appended", |d| d.with(|p| p.queue.len() == 2));

    // Switch open_mode to append: bare external open (folder), DropFiles, and OpenUri append.
    driver.send(Message::SetOpenMode(OpenMode::Append));
    driver.send(Message::OpenExternal {
        paths: vec![folder.clone()],
        mode: None,
    });
    driver.run_until("folder appended", |d| d.with(|p| p.queue.len() == 3));
    assert_eq!(driver.with(|p| p.queue.items()[2].path.clone()), c);

    driver.send(Message::DropFiles {
        paths: vec![d.clone()],
        from_playlist: false,
    });
    driver.run_until("dropped file appended", |d| d.with(|p| p.queue.len() == 4));

    let uri = meridian_desktop::exec::uri_of_path(&a);
    driver.send(Message::Mpris(MprisCommand::OpenUri(uri)));
    driver.run_until("mpris open_uri appended", |d| {
        d.with(|p| p.queue.len() == 5)
    });

    // Explicit --replace overrides open_mode = append and shows undoable replaced toast.
    driver.send(Message::OpenExternal {
        paths: vec![d.clone()],
        mode: Some(OpenMode::Replace),
    });
    driver.run_until("replace override", |drv| {
        drv.with(|p| p.queue.len() == 1 && p.queue.items()[0].path == d)
    });
    assert!(driver.shows("Playlist replaced"));

    // Dropping on a 1-track queue with open_mode = replace replaces directly without modal.
    driver.send(Message::SetOpenMode(OpenMode::Replace));
    driver.send(Message::DropFiles {
        paths: vec![folder],
        from_playlist: false,
    });
    driver.run_until("drop replaced with folder", |d| {
        d.with(|p| p.queue.len() == 1 && p.queue.items()[0].path == c)
    });
}

#[test]
fn keep_in_background_updates_sender_and_controls_mpris_open_uri_raise() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "bg.wav", 1);
    let uri = meridian_desktop::exec::uri_of_path(&track);
    let settings = Settings::in_folder(&dir.path().join("settings"));

    let mut driver = new_driver_with_settings(dir.path(), settings.clone());
    assert_eq!(driver.keep_in_background(), Some(false));
    assert_eq!(driver.raised_count(), 0);

    // Foreground mode: MPRIS OpenUri raises the window.
    driver.send(Message::Mpris(MprisCommand::OpenUri(uri.clone())));
    driver.run_until("track queued", |d| d.with(|p| p.queue.len() == 1));
    assert_eq!(driver.raised_count(), 1);

    // Enabling keep_in_background updates Sender immediately and suppresses OpenUri raise.
    driver.send(Message::SetKeepInBackground(true));
    assert_eq!(driver.keep_in_background(), Some(true));
    driver.send(Message::Mpris(MprisCommand::OpenUri(uri)));
    driver.settle();
    assert_eq!(driver.raised_count(), 1);

    // External config.toml edit watched via subscription propagates back to Sender.
    config::save(
        &settings,
        Config {
            open_mode: OpenMode::Append,
            keep_in_background: false,
        },
    );
    driver.run_until("config file watch updates Pulse", |d| {
        d.with(|p| !p.config.keep_in_background && p.config.open_mode == OpenMode::Append)
    });
    assert_eq!(driver.keep_in_background(), Some(false));
}

#[test]
fn stop_after_current_stops_without_advancing_and_resets_on_stop_or_clear() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "01.wav", 1);
    let b = write_wav(dir.path(), "02.wav", 1);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![a.clone(), b.clone()],
        replace: true,
    });
    driver.run_until("tracks queued", |d| {
        d.with(|p| p.queue.len() == 2 && p.is_playing())
    });

    // Even with RepeatMode::Queue active, armed stop_after_current stops on TrackEnded and disarms.
    driver.send(Message::CycleRepeat);
    assert_eq!(driver.with(|p| p.queue.repeat()), RepeatMode::Queue);
    driver.send(Message::ToggleStopAfterCurrent);
    assert!(driver.with(|p| p.stop_after_current));

    // Pause and resume leave stop_after_current armed.
    driver.send(Message::Pause);
    assert!(driver.with(|p| p.stop_after_current));
    driver.send(Message::Play);
    assert!(driver.with(|p| p.stop_after_current));

    let generation = driver.with(|p| p.engine.generation());
    driver.send(Message::Engine(EngineEvent::TrackEnded { generation }));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    assert!(!driver.with(|p| p.stop_after_current));

    // Manual Stop resets stop_after_current.
    driver.send(Message::Play);
    driver.send(Message::ToggleStopAfterCurrent);
    assert!(driver.with(|p| p.stop_after_current));
    driver.send(Message::Stop);
    assert!(!driver.with(|p| p.stop_after_current));

    // ClearQueue (confirmed) resets stop_after_current.
    driver.send(Message::Play);
    driver.send(Message::ToggleStopAfterCurrent);
    assert!(driver.with(|p| p.stop_after_current));
    driver.send(Message::ClearQueue);
    driver.send(Message::ConfirmPending);
    assert!(!driver.with(|p| p.stop_after_current));

    // ToggleStopAfterCurrent on an empty queue is a no-op.
    driver.send(Message::ToggleStopAfterCurrent);
    assert!(!driver.with(|p| p.stop_after_current));

    // RepeatMode::One is also stopped cleanly when stop_after_current is armed.
    driver.send(Message::OpenPaths {
        paths: vec![a, b],
        replace: true,
    });
    driver.run_until("requeued", |d| d.with(|p| p.queue.len() == 2));
    driver.send(Message::CycleRepeat);
    assert_eq!(driver.with(|p| p.queue.repeat()), RepeatMode::One);
    driver.send(Message::ToggleStopAfterCurrent);
    let generation = driver.with(|p| p.engine.generation());
    driver.send(Message::Engine(EngineEvent::TrackEnded { generation }));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert!(!driver.with(|p| p.stop_after_current));
}

#[test]
fn undo_preserves_playing_audio_when_present_and_stops_when_absent() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "a.wav", 2);
    let b = write_wav(dir.path(), "b.wav", 2);
    let c = write_wav(dir.path(), "c.wav", 2);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![a.clone(), b.clone()],
        replace: true,
    });
    driver.run_until("initial queue ready", |d| {
        d.with(|p| p.queue.len() == 2 && p.is_playing())
    });
    assert!(!driver.with(Pulse::can_undo));

    // Replace with [b, c] -> playing b (which IS in the prior [a, b] queue).
    driver.send(Message::OpenPaths {
        paths: vec![b.clone(), c.clone()],
        replace: true,
    });
    driver.run_until("replaced with b and c", |d| {
        d.with(|p| p.queue.items().first().map(|i| &i.path) == Some(&b))
    });
    assert!(driver.with(Pulse::can_undo));
    let gen_before_undo = driver.with(|p| p.engine.generation());

    // Ctrl+Z restores [a, b], maps current to b (index 1), and keeps audio playing without reload.
    driver.shortcut("<Control>z");
    assert_eq!(driver.with(|p| p.queue.len()), 2);
    assert_eq!(driver.with(|p| p.queue.items()[0].path.clone()), a);
    assert_eq!(driver.with(|p| p.queue.items()[1].path.clone()), b);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert!(driver.with(Pulse::is_playing));
    assert_eq!(
        driver.with(|p| p.engine.generation()),
        gen_before_undo,
        "engine must not cut or restart when the playing track exists in restored queue"
    );

    // Replace with [c] (NOT in [a, b]) -> undo stops playback deterministically and restores marker.
    driver.send(Message::OpenPaths {
        paths: vec![c.clone()],
        replace: true,
    });
    driver.run_until("replaced with c", |d| {
        d.with(|p| p.queue.len() == 1 && p.queue.items()[0].path == c && p.is_playing())
    });
    driver.send(Message::Undo);
    assert_eq!(driver.with(|p| p.queue.len()), 2);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);

    // ClearQueue (confirmed) -> undo restores queue in Stopped state and is never persisted across restart.
    driver.send(Message::ClearQueue);
    driver.send(Message::ConfirmPending);
    assert!(driver.with(|p| p.queue.is_empty()));
    assert!(driver.with(Pulse::can_undo));
    driver.send(Message::Undo);
    assert_eq!(driver.with(|p| p.queue.len()), 2);
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);

    // Fresh restart has empty in-memory undo stack.
    let restarted = new_driver(dir.path());
    assert!(!restarted.with(Pulse::can_undo));
}

fn setup_four_track_queue_panel(
    dir: &Path,
) -> (
    AppDriver<Pulse>,
    Vec<std::path::PathBuf>,
    Vec<u64>,
    f32,
    f32,
    f32,
) {
    let (driver, ids) = super::docked_playlist(dir, 4);
    let tracks = driver.with(|p| p.queue.items().iter().map(|i| i.path.clone()).collect());
    let rows = super::PlaylistRows::of(&driver);
    (
        driver,
        tracks,
        ids,
        rows.handle_x(false),
        rows.y(0),
        rows.below_last(),
    )
}

#[test]
fn single_and_multi_item_dnd_reorder_preserve_shuffle_order() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _tracks, ids, handle_x, row0_y, below_row3_y) =
        setup_four_track_queue_panel(dir.path());

    // Single-item drag with shuffle OFF moves row 0 to the end.
    driver.pointer_move(handle_x, row0_y);
    driver.pointer_down(handle_x, row0_y);
    driver.pointer_move(handle_x, row0_y + 12.0);
    assert_eq!(driver.with(|p| p.reorder.dragging().copied()), Some(ids[0]));
    driver.pointer_move(handle_x, below_row3_y);
    driver.pointer_up();
    assert_eq!(
        driver.with(|p| p.queue.items().iter().map(|i| i.id).collect::<Vec<_>>()),
        [ids[1], ids[2], ids[3], ids[0]]
    );
    assert_eq!(
        driver.with(|p| p.queue.current().map(|i| i.id)),
        Some(ids[0])
    );

    // Enable shuffle, multi-select non-contiguous [ids[1], ids[3]], and drag down.
    driver.send(Message::ToggleShuffle);
    let shuffle_ids_before: Vec<u64> = driver.with(|p| {
        let items = p.queue.items();
        p.queue
            .shuffle_order()
            .iter()
            .map(|&idx| items[idx].id)
            .collect()
    });
    driver.send(Message::ToggleTrackSelected(ids[1]));
    driver.send(Message::ToggleTrackSelected(ids[3]));
    assert_eq!(driver.with(|p| p.selected_ids.clone()), [ids[1], ids[3]]);

    driver.pointer_move(handle_x, row0_y);
    driver.pointer_down(handle_x, row0_y);
    driver.pointer_move(handle_x, row0_y + 12.0);
    assert_eq!(
        driver.with(|p| p.reorder.dragging_items().to_vec()),
        [ids[1], ids[3]]
    );
    driver.pointer_move(handle_x, below_row3_y);
    driver.pointer_up();

    // Block [ids[1], ids[3]] landed contiguously at the end -> [ids[2], ids[0], ids[1], ids[3]].
    let order_after: Vec<u64> =
        driver.with(|p| p.queue.items().iter().map(|item| item.id).collect());
    assert_eq!(order_after, [ids[2], ids[0], ids[1], ids[3]]);
    assert_eq!(
        driver.with(|p| p.queue.current().map(|i| i.id)),
        Some(ids[0])
    );
    let shuffle_ids_after: Vec<u64> = driver.with(|p| {
        let items = p.queue.items();
        p.queue
            .shuffle_order()
            .iter()
            .map(|&idx| items[idx].id)
            .collect()
    });
    assert_eq!(shuffle_ids_after, shuffle_ids_before);
}

#[test]
fn active_drag_cancels_on_clear_or_replace_and_multi_select_edits_queue() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, tracks, ids, handle_x, row0_y, _below_row3_y) =
        setup_four_track_queue_panel(dir.path());

    // Shift multi-selected [ids[1], ids[2]] up by 1.
    driver.send(Message::SetSelection(vec![ids[1], ids[2]]));
    driver.send(Message::MoveSelectedTracks(-1));
    let shifted: Vec<u64> = driver.with(|p| p.queue.items().iter().map(|item| item.id).collect());
    assert_eq!(shifted, [ids[1], ids[2], ids[0], ids[3]]);

    // Starting a drag then clearing (confirmed) cancels the active drag cleanly.
    driver.pointer_move(handle_x, row0_y);
    driver.pointer_down(handle_x, row0_y);
    driver.pointer_move(handle_x, row0_y + 12.0);
    assert!(driver.with(|p| p.reorder.dragging().is_some()));
    driver.send(Message::ClearQueue);
    driver.send(Message::ConfirmPending);
    assert!(driver.with(|p| p.reorder.dragging().is_none()));
    assert!(driver.with(|p| p.selected_ids.is_empty()));
    driver.pointer_up();

    // Undo, start a drag, then replace queue -> cancels active drag cleanly.
    driver.send(Message::Undo);
    driver.settle();
    driver.pointer_move(handle_x, row0_y);
    driver.pointer_down(handle_x, row0_y);
    driver.pointer_move(handle_x, row0_y + 12.0);
    assert!(driver.with(|p| p.reorder.dragging().is_some()));
    driver.send(Message::OpenPaths {
        paths: vec![tracks[0].clone()],
        replace: true,
    });
    driver.run_until("replaced cancels drag", |d| {
        d.with(|p| p.queue.len() == 1 && p.reorder.dragging().is_none())
    });
    driver.pointer_up();

    // Undo back to 4 tracks and verify SelectTrackRange + RemoveSelectedTracks (confirmed).
    driver.send(Message::Undo);
    driver.send(Message::SelectTrackRange(ids[1]));
    driver.send(Message::RemoveSelectedTracks);
    if driver.with(|p| p.pending_confirm.is_some()) {
        driver.send(Message::ConfirmPending);
    }
    assert!(driver.with(|p| p.queue.len() < 4));
}

#[test]
fn global_shortcuts_events_update_state_and_drive_playback() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "1.wav", 1);
    let b = write_wav(dir.path(), "2.wav", 1);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![a, b],
        replace: true,
    });
    driver.run_until("tracks queued", |d| d.with(|p| p.queue.len() == 2));

    // Configurable portals enable ConfigureShortcuts.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Ready {
        can_configure: true,
        shortcuts: vec![BoundShortcut {
            action: ShortcutAction::Play,
            description: "Play".to_owned(),
            trigger_description: String::new(),
        }],
    }));
    assert_eq!(
        driver.with(|p| p.global_shortcuts_state.status),
        GlobalShortcutsStatus::Ready
    );
    assert!(driver.with(Pulse::can_configure_global_shortcuts));

    // Activated signals drive playback and stop-after-current.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Pause,
    )));
    assert!(!driver.with(Pulse::is_playing));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Play,
    )));
    assert!(driver.with(Pulse::is_playing));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Next,
    )));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Previous,
    )));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::StopAfterCurrent,
    )));
    assert!(driver.with(|p| p.stop_after_current));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Stop,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert!(!driver.with(|p| p.stop_after_current));

    // Unsupported ConfigureShortcuts keeps status Ready while hiding the configure button.
    driver.send(Message::GlobalShortcuts(
        GlobalShortcutsEvent::ConfigureUnsupported,
    ));
    assert!(!driver.with(Pulse::can_configure_global_shortcuts));

    // Declined enables ConfigureShortcuts when supported and hides it otherwise.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    assert_eq!(
        driver.with(|p| p.global_shortcuts_state.status),
        GlobalShortcutsStatus::Declined
    );
    assert!(driver.with(Pulse::can_configure_global_shortcuts));

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: false,
    }));
    assert_eq!(
        driver.with(|p| p.global_shortcuts_state.status),
        GlobalShortcutsStatus::Declined
    );
    assert!(!driver.with(Pulse::can_configure_global_shortcuts));

    // Unavailable reports Unavailable cleanly.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Unavailable));
    assert_eq!(
        driver.with(|p| p.global_shortcuts_state.status),
        GlobalShortcutsStatus::Unavailable
    );
    assert!(!driver.with(Pulse::can_configure_global_shortcuts));
}

#[test]
fn global_shortcuts_portal_events_drive_playback_and_configure_keeps_retry_pending() {
    use meridian_toolkit::global_shortcuts::{
        BoundShortcut as ToolkitBoundShortcut, ShortcutEvent,
    };

    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "1.wav", 1);
    let b = write_wav(dir.path(), "2.wav", 1);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![a, b],
        replace: true,
    });
    driver.run_until("tracks queued", |d| d.with(|p| p.queue.len() == 2));

    driver.send(Message::GlobalShortcutsPortal(ShortcutEvent::Activated {
        shortcut_id: "pause".to_owned(),
        timestamp: 1,
        activation_token: None,
    }));
    assert!(!driver.with(Pulse::is_playing));

    driver.send(Message::GlobalShortcutsPortal(
        ShortcutEvent::ShortcutsChanged(vec![ToolkitBoundShortcut::new("play", "", "Ctrl+Alt+P")]),
    ));
    assert_eq!(driver.with(|p| p.global_shortcuts_state.shortcuts.len()), 1);

    driver.send(Message::GlobalShortcutsPortal(ShortcutEvent::Closed));
    assert_eq!(
        driver.with(|p| p.global_shortcuts_state.status),
        GlobalShortcutsStatus::Unavailable
    );

    // Configuring while a retry bind is pending leaves retry_pending intact until bind finishes.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    driver.send(Message::RetryGlobalShortcuts);
    assert!(driver.with(|p| p.global_shortcuts_state.retry_pending));
    driver.send(Message::ConfigureGlobalShortcuts);
    driver.send(Message::GlobalShortcutsConfigureDone);
    assert!(driver.with(|p| p.global_shortcuts_state.retry_pending));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    assert!(!driver.with(|p| p.global_shortcuts_state.retry_pending));
}

#[test]
fn playlist_ui_state_persists_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut driver = new_driver(dir.path());
        driver.send(Message::SetPlaylistVisible(true));
        driver.send(Message::SetPlaylistDetached(true));
        driver.send(Message::SetExpandedHeight(580));
    }

    let restored = new_driver(dir.path());
    assert!(restored.with(|p| p.playlist_visible));
    assert!(restored.with(|p| p.playlist_detached));
    assert_eq!(restored.with(|p| p.expanded_height), Some(580));
}

#[test]
fn memoized_playlist_updates_on_meta_selection_active_track_and_detach() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = super::docked_playlist(dir.path(), 12);

    // Playback seek and spectrum ticks keep the memoized playlist intact.
    driver.send(Message::SeekBy(1));
    driver.send(Message::SpectrumTick);
    assert!(driver.shows("01-track"));

    // Metadata updates invalidate the memoized playlist immediately.
    let path1 = driver.with(|p| p.queue.items()[1].path.clone());
    driver.send(Message::MetaBatch(vec![(
        ids[1],
        path1,
        crate::metadata::TrackMeta {
            title: "Renamed Track Two".to_owned(),
            artist: Some("Aurora".to_owned()),
            album: None,
            duration: Some(std::time::Duration::from_secs(125)),
            cover: None,
        },
    )]));
    assert!(driver.shows("Renamed Track Two"), "{:?}", driver.texts());
    assert!(driver.shows("Aurora"), "{:?}", driver.texts());

    // Selection and choosing mode invalidate the memoized playlist cleanly.
    driver.press("Select Tracks");
    driver.send(Message::ToggleTrackSelected(ids[0]));
    driver.send(Message::ToggleTrackSelected(ids[3]));
    assert!(driver.shows("2 Selected"));
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), [ids[0], ids[3]]);
    assert!(driver.with(|p| p.is_selected(ids[0]) && p.is_selected(ids[3])));
    assert!(!driver.with(|p| p.is_selected(ids[1])));

    // Moving a single track re-sorts multi-selection back to visual queue order.
    driver.send(Message::MoveTrack(ids[3], -3));
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), [ids[3], ids[0]]);

    // Switching to detached playlist keeps metadata and selection in sync.
    driver.press("Detach Playlist");
    assert!(driver.shows("Renamed Track Two"));
    assert!(driver.shows("2 Selected"));
}

#[test]
fn large_selection_and_idle_reorder_preserve_order_and_skip_noop_rebuilds() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver(dir.path());
    let paths: Vec<_> = (0..250)
        .map(|i| dir.path().join(format!("track_{i:03}.wav")))
        .collect();
    driver.send(Message::CollectedPaths {
        generation: 0,
        paths,
        replace: true,
        origin: crate::OpenOrigin::External,
    });
    let ids: Vec<u64> = driver.with(|p| p.queue.ids().to_vec());
    assert_eq!(ids.len(), 250);

    // Toggle 100 scattered tracks out of order: selected_ids stays in visual queue order.
    let mut chosen = Vec::new();
    for idx in (0..250).step_by(3).rev() {
        driver.send(Message::ToggleTrackSelected(ids[idx]));
        chosen.push(ids[idx]);
    }
    chosen.reverse();
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), chosen);
    for &id in &ids {
        assert_eq!(
            driver.with(|p| p.is_selected(id)),
            chosen.contains(&id),
            "is_selected must match selected_ids for track {id}"
        );
    }

    // Shift selected block down and remove it (confirmed), pruning selection cleanly.
    driver.send(Message::MoveSelectedTracks(2));
    assert_eq!(driver.with(|p| p.queue.len()), 250);
    driver.send(Message::RemoveSelectedTracks);
    assert!(driver.with(|p| p.pending_confirm.is_some()));
    driver.send(Message::ConfirmPending);
    assert_eq!(driver.with(|p| p.queue.len()), 250 - chosen.len());
    assert!(driver.with(|p| p.selected_ids().is_empty()));

    // Idle reorder events that start no drag do not trigger view rebuilds.
    let mut app = Pulse::new_for_test(
        driver.sender(),
        dir.path().join("idle-reorder.json"),
        dir.path().join("idle-cache"),
    );
    let mut moved = meridian_toolkit::Drag::new(meridian_toolkit::DragPhase::Moved);
    moved.x = 50.0;
    moved.y = 50.0;
    assert!(!meridian_toolkit::App::update_changed(
        &mut app,
        Message::QueueReorder(meridian_toolkit::ReorderEvent::Dragged(moved)),
    ));
}

#[test]
fn configure_shortcuts_failure_shows_error_toast() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver(dir.path());
    driver.send(Message::GlobalShortcuts(
        GlobalShortcutsEvent::ConfigureFailed("denied".to_owned()),
    ));
    assert!(
        driver.shows("Cannot configure global shortcuts: denied"),
        "expected toast with configure error, got {:?}",
        driver.texts()
    );
}

const STILL_DECLINED_TEXT: &str =
    "Global shortcuts are still declined. Allow them in system settings first.";

#[test]
fn declined_global_shortcuts_toast_only_on_manual_retry() {
    let dir = tempfile::tempdir().unwrap();

    // Startup Declined produces no toast; manual retry with Preferences closed shows a toast.
    let mut driver = new_driver(dir.path());
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    assert!(driver.with(Pulse::can_configure_global_shortcuts));
    assert!(!driver.shows(STILL_DECLINED_TEXT));

    driver.send(Message::RetryGlobalShortcuts);
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    assert!(
        driver.shows(STILL_DECLINED_TEXT),
        "expected still-declined toast, got {:?}",
        driver.texts()
    );
    assert!(!driver.with(|p| p.global_shortcuts_state.retry_pending));

    // Unavailable clears a pending manual retry so a later Declined stays silent.
    let mut reset = new_driver(dir.path());
    reset.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    reset.send(Message::RetryGlobalShortcuts);
    reset.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Unavailable));
    reset.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    assert!(!reset.shows(STILL_DECLINED_TEXT));
}

#[test]
fn declined_preferences_shows_actions_notice_on_retry_and_recovers_on_ready() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver(dir.path());
    driver.send(Message::SetPreferencesOpen(true));

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    assert!(driver.shows("Configure Global Shortcuts"));
    assert!(driver.shows("Try Again"));
    assert!(!driver.shows(STILL_DECLINED_TEXT));

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: false,
    }));
    assert!(!driver.with(Pulse::can_configure_global_shortcuts));
    assert!(!driver.shows("Configure Global Shortcuts"));
    assert!(driver.shows("Try Again"));

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    driver.press("Try Again");
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    assert!(driver.shows(STILL_DECLINED_TEXT));

    // Opening shortcut settings or closing Preferences clears the still-declined notice.
    driver.press("Configure Global Shortcuts");
    assert!(!driver.shows(STILL_DECLINED_TEXT));

    driver.press("Try Again");
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Declined {
        can_configure: true,
    }));
    assert!(driver.shows(STILL_DECLINED_TEXT));
    driver.send(Message::SetPreferencesOpen(false));
    driver.send(Message::SetPreferencesOpen(true));
    assert!(!driver.shows(STILL_DECLINED_TEXT));

    // Manual retry followed by Ready recovers cleanly and displays bound shortcuts.
    driver.press("Try Again");
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Ready {
        can_configure: true,
        shortcuts: vec![BoundShortcut {
            action: ShortcutAction::Play,
            description: "Play / Restart".to_owned(),
            trigger_description: "Ctrl+Alt+P".to_owned(),
        }],
    }));
    assert_eq!(
        driver.with(|p| p.global_shortcuts_state.status),
        GlobalShortcutsStatus::Ready
    );
    assert!(!driver.with(|p| p.global_shortcuts_state.retry_pending));
    assert!(!driver.shows(STILL_DECLINED_TEXT));
    assert!(driver.shows("Play / Restart"));
    assert!(driver.shows("Ctrl+Alt+P"));
    assert!(!driver.shows("Try Again"));
}

#[test]
fn global_shortcut_play_handles_playing_paused_stopped_and_empty_queue() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "01-a.wav", 6);
    let b = write_wav(dir.path(), "02-b.wav", 6);

    let mut driver = new_driver(dir.path());

    // Empty queue stays stopped.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Play,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);

    driver.send(Message::OpenPaths {
        paths: vec![a, b],
        replace: true,
    });
    driver.run_until("tracks queued and waveform ready", |d| {
        d.with(|p| p.queue.len() == 2 && p.current_waveform_bins().is_some())
    });

    // Playing at 0:03 -> Play pauses at 0:03 without resetting position.
    driver.send(Message::Scrub(0.5, false));
    assert_eq!(driver.with(Pulse::current_position), Duration::from_secs(3));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Play,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    assert_eq!(
        driver.with(|p| p.last_position),
        Duration::from_secs(3),
        "Play while playing must pause at the current position"
    );

    // Paused at 0:03 -> Pause resumes from 0:03.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Pause,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Playing);
    assert_eq!(
        driver.with(Pulse::current_position),
        Duration::from_secs(3),
        "Pause after Play-pause must resume from paused position"
    );

    // Paused at 0:03 -> Play starts current track from 0:00.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Play,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Play,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Playing);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    assert_eq!(
        driver.with(|p| p.last_position),
        Duration::ZERO,
        "Play while paused must play the current track from 0:00"
    );
    assert_eq!(driver.with(|p| p.engine.position()), Duration::ZERO);
    assert_eq!(driver.with(|p| p.displayed_second), 0);
    assert_eq!(driver.with(|p| p.mpris.position_us()), 0);

    // Stopped (even after scrubbing to 0:03) -> Play starts current track from 0:00.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Next,
    )));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    driver.send(Message::Stop);
    driver.send(Message::Scrub(0.5, false));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert_eq!(
        driver.with(|p| p.last_position),
        std::time::Duration::from_secs(3)
    );
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Play,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Playing);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert_eq!(
        driver.with(|p| p.last_position),
        std::time::Duration::ZERO,
        "Play while stopped must start from 0:00"
    );
    assert_eq!(
        driver.with(|p| p.engine.position()),
        std::time::Duration::ZERO
    );
}

#[test]
fn global_shortcut_pause_toggles_playing_and_paused_without_starting_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "01-a.wav", 6);

    let mut driver = new_driver(dir.path());

    // Empty queue stays stopped.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Pause,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);

    driver.send(Message::OpenPaths {
        paths: vec![a],
        replace: true,
    });
    driver.run_until("track queued and waveform ready", |d| {
        d.with(|p| p.queue.len() == 1 && p.current_waveform_bins().is_some())
    });

    // Playing at 0:03 -> Pause pauses at 0:03.
    driver.send(Message::Scrub(0.5, false));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Pause,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);
    assert_eq!(
        driver.with(|p| p.last_position),
        std::time::Duration::from_secs(3)
    );

    // Paused at 0:03 -> Pause resumes playing at 0:03.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Pause,
    )));
    assert_eq!(
        driver.with(|p| p.status),
        PlaybackStatus::Playing,
        "Pause while paused must unpause and resume playback"
    );
    assert_eq!(
        driver.with(Pulse::current_position),
        std::time::Duration::from_secs(3)
    );

    // Stopped -> Pause stays stopped at 0:00.
    driver.send(Message::Stop);
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Pause,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert_eq!(driver.with(|p| p.last_position), std::time::Duration::ZERO);
}

#[test]
fn stop_shortcut_and_in_app_stop_reset_position_to_zero_in_every_state() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "01-a.wav", 6);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![a],
        replace: true,
    });
    driver.run_until("track queued and waveform ready", |d| {
        d.with(|p| p.queue.len() == 1 && p.current_waveform_bins().is_some())
    });

    // Global shortcut Stop while playing at 0:03 resets to 0:00 and disarms stop-after-current.
    driver.send(Message::Scrub(0.5, false));
    driver.send(Message::ToggleStopAfterCurrent);
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Stop,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert!(!driver.with(|p| p.stop_after_current));
    assert_eq!(driver.with(|p| p.last_position), std::time::Duration::ZERO);
    assert_eq!(
        driver.with(|p| p.engine.position()),
        std::time::Duration::ZERO
    );
    assert_eq!(driver.with(|p| p.displayed_second), 0);
    assert_eq!(driver.with(|p| p.mpris.position_us()), 0);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));

    // In-app Stop while paused at 0:03 resets to 0:00.
    driver.send(Message::Play);
    driver.send(Message::Scrub(0.5, false));
    driver.send(Message::Pause);
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);
    driver.send(Message::Stop);
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert_eq!(driver.with(|p| p.last_position), std::time::Duration::ZERO);
    assert_eq!(
        driver.with(|p| p.engine.position()),
        std::time::Duration::ZERO
    );
    assert_eq!(driver.with(|p| p.displayed_second), 0);
    assert_eq!(driver.with(|p| p.mpris.position_us()), 0);

    // Stop while stopped after scrubbing resets position to 0:00.
    driver.send(Message::Scrub(0.5, false));
    assert_eq!(
        driver.with(|p| p.last_position),
        std::time::Duration::from_secs(3)
    );
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Stop,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert_eq!(driver.with(|p| p.last_position), std::time::Duration::ZERO);
    assert_eq!(
        driver.with(|p| p.engine.position()),
        std::time::Duration::ZERO
    );
}

#[test]
fn global_shortcut_previous_and_next_step_tracks_across_all_states() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "01-a.wav", 8);
    let b = write_wav(dir.path(), "02-b.wav", 8);
    let c = write_wav(dir.path(), "03-c.wav", 8);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![a, b, c],
        replace: true,
    });
    driver.run_until("tracks queued and waveform ready", |d| {
        d.with(|p| p.queue.len() == 3 && p.current_waveform_bins().is_some())
    });

    // Next while playing -> track 1 playing at 0:00.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Next,
    )));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Playing);
    assert_eq!(driver.with(|p| p.last_position), std::time::Duration::ZERO);

    // Previous while playing past 3s (0:04) -> jumps straight to track 0 at 0:00.
    driver.run_until("track 1 waveform ready", |d| {
        d.with(|p| p.current_waveform_bins().is_some())
    });
    driver.send(Message::Scrub(0.5, false));
    assert_eq!(
        driver.with(Pulse::current_position),
        std::time::Duration::from_secs(4)
    );
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Previous,
    )));
    assert_eq!(
        driver.with(|p| p.queue.current_index()),
        Some(0),
        "Previous Track global shortcut must jump to previous track even past 3s"
    );
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Playing);
    assert_eq!(driver.with(|p| p.last_position), std::time::Duration::ZERO);

    // Next while paused -> advances to track 1 paused at 0:00.
    driver.send(Message::Pause);
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Next,
    )));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);

    // Previous while paused past 3s -> jumps to track 0 paused at 0:00.
    driver.send(Message::Scrub(0.5, false));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Previous,
    )));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);

    // Next while stopped -> advances to track 1 paused at 0:00.
    driver.send(Message::Stop);
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Next,
    )));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);

    // Previous while stopped -> jumps to track 0 paused at 0:00.
    driver.send(Message::Stop);
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Previous,
    )));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);

    // Resume playing before checking end-of-queue stop.
    driver.send(Message::Play);
    // Next past the last track (Repeat Off) stops cleanly with engine position reset to 0:00.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Next,
    )));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Next,
    )));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(2));
    driver.run_until("track 2 waveform ready", |d| {
        d.with(|p| p.current_waveform_bins().is_some())
    });
    driver.send(Message::Scrub(0.5, false));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::Next,
    )));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert_eq!(driver.with(|p| p.last_position), std::time::Duration::ZERO);
    assert_eq!(
        driver.with(|p| p.engine.position()),
        std::time::Duration::ZERO,
        "end-of-queue stop must reset engine position to 0:00"
    );
}

#[test]
fn manual_next_and_previous_keep_paused_or_stopped_state_while_auto_advance_plays() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_wav(dir.path(), "01-a.wav", 8);
    let b = write_wav(dir.path(), "02-b.wav", 8);
    let c = write_wav(dir.path(), "03-c.wav", 8);

    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![a, b, c],
        replace: true,
    });
    driver.run_until("tracks queued", |d| {
        d.with(|p| p.queue.len() == 3 && p.current_waveform_bins().is_some())
    });

    // Pause, then step Next and Previous via UI messages -> stay paused at 0:00.
    driver.send(Message::Pause);
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);
    driver.send(Message::Next);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);
    assert_eq!(driver.with(|p| p.last_position), std::time::Duration::ZERO);

    driver.send(Message::Previous);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);

    // Paused past 3s -> Previous restarts current track and stays paused.
    driver.send(Message::Scrub(0.5, false));
    assert_eq!(
        driver.with(Pulse::current_position),
        std::time::Duration::from_secs(4)
    );
    driver.send(Message::Previous);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);
    assert_eq!(driver.with(|p| p.last_position), std::time::Duration::ZERO);

    // Stopped -> MPRIS Next and Previous load track paused without starting playback.
    driver.send(Message::Stop);
    driver.send(Message::Mpris(MprisCommand::Next));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);

    driver.send(Message::Stop);
    driver.send(Message::Mpris(MprisCommand::Previous));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Paused);

    // Playing -> Next and natural TrackEnded auto-advance both continue playing.
    driver.send(Message::Play);
    driver.send(Message::Next);
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Playing);

    let generation = driver.with(|p| p.engine.generation());
    driver.send(Message::Engine(EngineEvent::TrackEnded { generation }));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(2));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Playing);
}

#[test]
fn global_shortcut_seek_forward_and_backward_step_repeat_clamp_and_handle_zero_duration() {
    let dir = tempfile::tempdir().unwrap();
    // 10s track -> 2% step = 200ms.
    let track = write_wav(dir.path(), "01-ten.wav", 10);

    // Empty queue no-ops cleanly and does not arm repeat.
    let mut driver = new_driver(dir.path());
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::SeekForward,
    )));
    assert!(driver.with(|p| p.shortcut_repeat.active().is_none()));
    assert_eq!(driver.with(Pulse::current_position), Duration::ZERO);

    // Zero-duration track no-ops cleanly and does not arm repeat.
    let zero_path = dir.path().join("00-zero.wav");
    std::fs::write(&zero_path, b"not-audio").unwrap();
    driver.send(Message::OpenPaths {
        paths: vec![zero_path],
        replace: true,
    });
    driver.run_until("zero track queued", |d| d.with(|p| p.queue.len() == 1));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::SeekForward,
    )));
    assert!(driver.with(|p| p.shortcut_repeat.active().is_none()));

    // Real 10s track: Activated steps +200ms immediately and arms held repeat.
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("10s waveform ready", |d| {
        d.with(|p| p.current_waveform_bins().is_some())
    });
    driver.send(Message::Pause);

    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::SeekForward,
    )));
    assert_eq!(
        driver.with(Pulse::current_position),
        Duration::from_millis(200)
    );
    assert_eq!(
        driver.with(|p| p.shortcut_repeat.active()),
        Some(ShortcutAction::SeekForward)
    );

    // Holding lets the repeat timer fire smoothly until Deactivated.
    driver.run_until("held seek forward repeats", |d| {
        d.with(Pulse::current_position) >= Duration::from_millis(600)
    });
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Deactivated(
        ShortcutAction::SeekForward,
    )));
    assert!(driver.with(|p| p.shortcut_repeat.active().is_none()));
    let after_release = driver.with(Pulse::current_position);
    std::thread::sleep(Duration::from_millis(160));
    driver.settle();
    assert_eq!(
        driver.with(Pulse::current_position),
        after_release,
        "Deactivated must stop seek repeat"
    );

    // Clamps to duration on forward seek and Duration::ZERO on backward seek.
    driver.send(Message::Scrub(0.99, false));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::SeekForward,
    )));
    assert_eq!(
        driver.with(Pulse::current_position),
        Duration::from_secs(10)
    );
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Deactivated(
        ShortcutAction::SeekForward,
    )));

    driver.send(Message::Scrub(0.01, false));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::SeekBackward,
    )));
    assert_eq!(driver.with(Pulse::current_position), Duration::ZERO);

    // Portal Unavailable cancels any held repeat cleanly.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Unavailable));
    assert!(driver.with(|p| p.shortcut_repeat.active().is_none()));
}

#[test]
fn global_shortcut_volume_up_and_down_step_repeat_unmute_and_clamp() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = new_driver(dir.path());
    assert!((driver.with(|p| p.volume) - 1.0).abs() < 1e-6);

    // VolumeDown steps -5% immediately, repeats while held, and stops on Deactivated.
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::VolumeDown,
    )));
    assert!((driver.with(|p| p.volume) - 0.95).abs() < 1e-6);
    driver.run_until("held volume down repeats", |d| {
        d.with(|p| p.volume <= 0.85 + 1e-6)
    });
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Deactivated(
        ShortcutAction::VolumeDown,
    )));
    assert!(driver.with(|p| p.shortcut_repeat.active().is_none()));
    let settled_vol = driver.with(|p| p.volume);
    std::thread::sleep(Duration::from_millis(140));
    driver.settle();
    assert!((driver.with(|p| p.volume) - settled_vol).abs() < 1e-6);

    // Clamp at 0.0 on VolumeDown.
    driver.send(Message::SetVolume(0.02));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::VolumeDown,
    )));
    assert!(driver.with(|p| p.volume).abs() < 1e-6);

    // Mute at an audible level, then activate VolumeUp: unmutes, steps +5%, replaces held
    // VolumeDown, and ignores stale Deactivated(VolumeDown).
    driver.send(Message::SetVolume(0.25));
    driver.send(Message::ToggleMute);
    assert!(driver.with(|p| p.muted));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::VolumeUp,
    )));
    assert!(!driver.with(|p| p.muted));
    assert!((driver.with(|p| p.volume) - 0.30).abs() < 1e-6);
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Deactivated(
        ShortcutAction::VolumeDown,
    )));
    assert_eq!(
        driver.with(|p| p.shortcut_repeat.active()),
        Some(ShortcutAction::VolumeUp)
    );
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Deactivated(
        ShortcutAction::VolumeUp,
    )));
    assert!(driver.with(|p| p.shortcut_repeat.active().is_none()));

    // Clamp at 1.0 on VolumeUp.
    driver.send(Message::SetVolume(0.98));
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
        ShortcutAction::VolumeUp,
    )));
    assert!((driver.with(|p| p.volume) - 1.0).abs() < 1e-6);
    driver.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Deactivated(
        ShortcutAction::VolumeUp,
    )));
}

fn assert_single_track_step_noop(
    driver: &mut AppDriver<Pulse>,
    expected_status: PlaybackStatus,
    expected_pos: Duration,
    selected_id: u64,
    action_name: &str,
    trigger: impl FnOnce(&mut AppDriver<Pulse>),
) {
    let gen_before = driver.with(|p| p.engine.generation());
    let mpris_pos_before = driver.with(|p| p.mpris.position_us());
    trigger(driver);
    assert_eq!(
        driver.with(|p| p.status),
        expected_status,
        "{action_name} changed single-track status"
    );
    assert_eq!(
        driver.with(|p| p.queue.current_index()),
        Some(0),
        "{action_name} changed single-track index"
    );
    assert_eq!(
        driver.with(Pulse::current_position),
        expected_pos,
        "{action_name} changed single-track position"
    );
    assert_eq!(
        driver.with(|p| p.engine.generation()),
        gen_before,
        "{action_name} reloaded or stopped single-track engine"
    );
    assert_eq!(
        driver.with(|p| p.mpris.position_us()),
        mpris_pos_before,
        "{action_name} altered single-track MPRIS position"
    );
    assert_eq!(
        driver.with(|p| p.selected_ids().to_vec()),
        [selected_id],
        "{action_name} cleared selection on single-track no-op"
    );
}

fn assert_single_track_capabilities_disabled(driver: &AppDriver<Pulse>, mode: RepeatMode) {
    assert!(!driver.with(|p| p.queue.can_go_next()), "{mode:?}");
    assert!(!driver.with(|p| p.queue.can_go_previous()), "{mode:?}");
    assert!(!driver.with(Pulse::can_step_previous), "{mode:?}");
    let mpris = driver.with(|p| p.mpris.state());
    assert!(!mpris.can_go_next, "MPRIS CanGoNext ({mode:?})");
    assert!(!mpris.can_go_previous, "MPRIS CanGoPrevious ({mode:?})");
    let standalone = driver.with(crate::ui::StandalonePlayback::of);
    assert!(!standalone.can_go_next, "Standalone Next ({mode:?})");
    assert!(
        !standalone.can_step_previous,
        "Standalone Previous ({mode:?})"
    );
}

type DriverAction = fn(&mut AppDriver<Pulse>);

fn single_track_step_triggers() -> [(&'static str, DriverAction); 10] {
    use meridian_toolkit::tray::TrayEvent;

    [
        ("Message::Next", |d| d.send(Message::Next)),
        ("Message::Previous", |d| d.send(Message::Previous)),
        ("<Control>Right", |d| d.shortcut("<Control>Right")),
        ("<Control>Left", |d| d.shortcut("<Control>Left")),
        ("ShortcutAction::Next", |d| {
            d.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
                ShortcutAction::Next,
            )));
        }),
        ("ShortcutAction::Previous", |d| {
            d.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
                ShortcutAction::Previous,
            )));
        }),
        ("MprisCommand::Next", |d| {
            d.send(Message::Mpris(MprisCommand::Next));
        }),
        ("MprisCommand::Previous", |d| {
            d.send(Message::Mpris(MprisCommand::Previous));
        }),
        ("Tray next", |d| {
            d.send(Message::Tray(TrayEvent::MenuItem {
                id: "next".to_owned(),
                activation_token: None,
            }));
        }),
        ("Tray previous", |d| {
            d.send(Message::Tray(TrayEvent::MenuItem {
                id: "previous".to_owned(),
                activation_token: None,
            }));
        }),
    ]
}

fn assert_single_track_auto_advance(driver: &mut AppDriver<Pulse>, solo_id: u64) {
    for mode in [RepeatMode::One, RepeatMode::Queue] {
        driver.send(Message::SetRepeat(mode));
        driver.send(Message::Play);
        driver.send(Message::Scrub(0.5, false));
        let generation = driver.with(|p| p.engine.generation());
        driver.send(Message::Engine(EngineEvent::TrackEnded { generation }));
        assert_eq!(driver.with(|p| p.status), PlaybackStatus::Playing);
        assert_eq!(driver.with(|p| p.queue.current_index()), Some(0));
        assert_eq!(driver.with(|p| p.last_position), Duration::ZERO);
        assert_ne!(driver.with(|p| p.engine.generation()), generation);
        assert_eq!(driver.with(|p| p.selected_ids().to_vec()), [solo_id]);
    }
    driver.send(Message::SetRepeat(RepeatMode::Off));
    driver.send(Message::Play);
    let generation = driver.with(|p| p.engine.generation());
    driver.send(Message::Engine(EngineEvent::TrackEnded { generation }));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert_eq!(driver.with(|p| p.last_position), Duration::ZERO);
}

#[test]
fn single_track_manual_previous_and_next_are_noops_while_auto_advance_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-solo.wav", 8);
    let mut driver = new_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track and waveform ready", |d| {
        d.with(|p| p.queue.len() == 1 && p.current_waveform_bins().is_some())
    });
    driver.shortcut("F8");
    let solo_id = driver.with(|p| p.queue.ids()[0]);
    driver.send(Message::SetSelection(vec![solo_id]));

    let pos = Duration::from_secs(4);
    let triggers = single_track_step_triggers();
    for mode in [RepeatMode::Off, RepeatMode::One, RepeatMode::Queue] {
        driver.send(Message::SetRepeat(mode));
        for status in [PlaybackStatus::Playing, PlaybackStatus::Paused] {
            driver.send(if status == PlaybackStatus::Playing {
                Message::Play
            } else {
                Message::Pause
            });
            driver.send(Message::Scrub(0.5, false));
            assert_eq!(driver.with(Pulse::current_position), pos);
            assert_single_track_capabilities_disabled(&driver, mode);
            for (name, trigger) in triggers {
                assert_single_track_step_noop(&mut driver, status, pos, solo_id, name, trigger);
            }
        }
    }
    assert_single_track_auto_advance(&mut driver, solo_id);
}

#[test]
fn single_track_step_messages_report_no_change() {
    use meridian_toolkit::App;

    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-solo.wav", 8);
    let driver = new_driver(dir.path());
    let mut app = Pulse::new_for_test(
        driver.sender(),
        dir.path().join("state-noop.json"),
        dir.path().join("cache-noop"),
    );
    app.apply(Message::CollectedPaths {
        generation: app.open_generation,
        paths: vec![track],
        replace: true,
        origin: crate::OpenOrigin::External,
    });
    app.queue.set_repeat(RepeatMode::Queue);
    app.seek_to(Duration::from_secs(4));

    for msg in [
        Message::Next,
        Message::Previous,
        Message::Mpris(MprisCommand::Next),
        Message::Mpris(MprisCommand::Previous),
        Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(ShortcutAction::Next)),
        Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(ShortcutAction::Previous)),
    ] {
        assert!(!App::update_changed(&mut app, msg));
    }
    assert_eq!(app.status, PlaybackStatus::Playing);
    assert_eq!(app.last_position, Duration::from_secs(4));
}

fn assert_step_clears_selection(
    driver: &mut AppDriver<Pulse>,
    selected: &[u64],
    selecting: bool,
    expected_index: usize,
    label: &str,
    trigger: DriverAction,
) {
    if selecting {
        driver.send(Message::SetSelecting(true));
    }
    driver.send(Message::SetSelection(selected.to_vec()));
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), selected);
    trigger(driver);
    assert_eq!(
        driver.with(|p| p.queue.current_index()),
        Some(expected_index),
        "{label} did not switch to index {expected_index}"
    );
    assert!(
        driver.with(|p| p.selected_ids.is_empty() && p.selected_set.is_empty()),
        "{label} left playlist selection populated"
    );
    assert_eq!(
        driver.with(|p| p.selection_anchor),
        None,
        "{label} left selection_anchor set"
    );
    assert!(
        !driver.with(|p| p.selecting),
        "{label} left selecting mode active"
    );
}

fn manual_switch_cases() -> [(&'static str, bool, usize, DriverAction); 8] {
    use meridian_toolkit::tray::TrayEvent;

    [
        ("UI Next Track", false, 1, |d| d.press("Next Track")),
        ("UI Previous Track", true, 0, |d| d.press("Previous Track")),
        ("<Control>Right", false, 1, |d| d.shortcut("<Control>Right")),
        ("<Control>Left", false, 0, |d| d.shortcut("<Control>Left")),
        ("MprisCommand::Next", false, 1, |d| {
            d.send(Message::Mpris(MprisCommand::Next));
        }),
        ("MprisCommand::Previous", false, 0, |d| {
            d.send(Message::Mpris(MprisCommand::Previous));
        }),
        ("Tray next", false, 1, |d| {
            d.send(Message::Tray(TrayEvent::MenuItem {
                id: "next".to_owned(),
                activation_token: None,
            }));
        }),
        ("Tray previous", false, 0, |d| {
            d.send(Message::Tray(TrayEvent::MenuItem {
                id: "previous".to_owned(),
                activation_token: None,
            }));
        }),
    ]
}

#[test]
fn manual_track_switch_clears_playlist_selection_while_auto_advance_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let tracks: Vec<_> = (1..=3)
        .map(|i| write_wav(dir.path(), &format!("{i:02}-track.wav"), 8))
        .collect();
    let mut driver = super::new_driver_sized(dir.path(), 360.0, 720.0);
    driver.send(Message::OpenPaths {
        paths: tracks,
        replace: true,
    });
    driver.run_until("tracks queued and waveform ready", |d| {
        d.with(|p| p.queue.len() == 3 && p.current_waveform_bins().is_some())
    });
    driver.shortcut("F8");
    driver.settle();
    let ids = super::queued_ids(&driver);

    for (label, selecting, expected_index, trigger) in manual_switch_cases() {
        assert_step_clears_selection(
            &mut driver,
            &[ids[0], ids[2]],
            selecting,
            expected_index,
            label,
            trigger,
        );
    }

    assert_step_clears_selection(
        &mut driver,
        &[ids[0], ids[2]],
        false,
        1,
        "ShortcutAction::Next",
        |d| {
            d.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
                ShortcutAction::Next,
            )));
        },
    );
    driver.run_until("track 1 waveform ready", |d| {
        d.with(|p| p.current_waveform_bins().is_some())
    });
    driver.send(Message::Scrub(0.5, false));
    assert_eq!(driver.with(Pulse::current_position), Duration::from_secs(4));
    assert_step_clears_selection(
        &mut driver,
        &[ids[1], ids[2]],
        true,
        0,
        "ShortcutAction::Previous",
        |d| {
            d.send(Message::GlobalShortcuts(GlobalShortcutsEvent::Activated(
                ShortcutAction::Previous,
            )));
        },
    );

    driver.send(Message::SetSelection(vec![ids[0], ids[2]]));
    let generation = driver.with(|p| p.engine.generation());
    driver.send(Message::Engine(EngineEvent::TrackEnded { generation }));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), [ids[0], ids[2]]);
    assert!(driver.with(|p| p.is_selected(ids[0]) && p.is_selected(ids[2])));
}

use std::time::Instant;

use meridian_toolkit::Modifiers;

use super::{PlaylistRows, docked_playlist, queued_ids};
use crate::{Message, Pulse, ui};

fn current_id(driver: &meridian_toolkit::testing::AppDriver<Pulse>) -> Option<u64> {
    driver.with(|p| p.queue.current().map(|item| item.id))
}

fn selected(driver: &meridian_toolkit::testing::AppDriver<Pulse>) -> Vec<u64> {
    driver.with(|p| p.selected_ids().to_vec())
}

#[test]
fn clicks_select_rows_modifiers_extend_the_selection_and_double_clicks_play() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = docked_playlist(dir.path(), 4);
    let rows = PlaylistRows::of(&driver);
    assert_eq!(current_id(&driver), Some(ids[0]));

    driver.click_at(rows.middle_x(), rows.y(2));
    assert_eq!(selected(&driver), [ids[2]]);
    assert_eq!(current_id(&driver), Some(ids[0]), "a click selects only");

    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    driver.send(ui::pressed_with(ids[0], control));
    assert_eq!(selected(&driver), [ids[0], ids[2]]);
    driver.send(ui::pressed_with(ids[3], shift));
    assert_eq!(selected(&driver), ids);
    driver.send(ui::pressed_with(ids[1], Modifiers::default()));
    assert_eq!(selected(&driver), [ids[1]]);

    driver.click_at(rows.middle_x(), rows.y(3));
    driver.click_at(rows.middle_x(), rows.y(3));
    assert_eq!(current_id(&driver), Some(ids[3]));
    assert!(driver.with(Pulse::is_playing));
}

#[test]
fn taps_play_rows_and_choosing_rows_taps_choose_them_for_the_action_pill() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = docked_playlist(dir.path(), 4);
    let rows = PlaylistRows::of(&driver);
    let tap = |driver: &mut meridian_toolkit::testing::AppDriver<Pulse>, index: usize| {
        let now = Instant::now();
        driver.touch_down(1, rows.middle_x(), rows.y(index), now);
        driver.touch_up(1, now);
    };

    tap(&mut driver, 2);
    assert_eq!(current_id(&driver), Some(ids[2]));
    assert_eq!(selected(&driver), [] as [u64; 0]);

    driver.press("Select Tracks");
    assert!(driver.with(|p| p.selecting));
    assert!(driver.shows("0 Selected"), "{:?}", driver.texts());
    assert!(driver.shows("Done"));

    tap(&mut driver, 0);
    driver.click_at(rows.middle_x(), rows.y(3));
    assert_eq!(selected(&driver), [ids[0], ids[3]]);
    assert_eq!(current_id(&driver), Some(ids[2]), "choosing never plays");
    assert!(driver.shows("2 Selected"));

    driver.press("Move Down");
    assert_eq!(queued_ids(&driver), [ids[1], ids[0], ids[2], ids[3]]);

    driver.press("Remove");
    assert!(driver.shows("Remove 2 Tracks?"));
    driver.press("Remove");
    assert_eq!(queued_ids(&driver), [ids[1], ids[2]]);
    assert_eq!(selected(&driver), [] as [u64; 0]);

    tap(&mut driver, 0);
    driver.press("Done");
    assert!(!driver.with(|p| p.selecting));
    assert_eq!(selected(&driver), [] as [u64; 0]);
    assert!(!driver.shows("Done"));

    // Escape leaves choosing rows too.
    driver.press("Select Tracks");
    driver.shortcut("Escape");
    assert!(!driver.with(|p| p.selecting));
}

#[test]
fn keys_move_the_selection_play_remove_reorder_undo_and_set_the_volume() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = docked_playlist(dir.path(), 3);
    driver.send(Message::SetVolume(0.5));

    driver.shortcut("Down");
    assert_eq!(selected(&driver), [ids[1]]);
    driver.shortcut("Down");
    driver.shortcut("Down");
    assert_eq!(selected(&driver), [ids[2]]);
    driver.shortcut("Up");
    assert_eq!(selected(&driver), [ids[1]]);
    assert!((driver.with(|p| p.volume) - 0.5).abs() < 1e-4);

    driver.shortcut("Return");
    assert_eq!(current_id(&driver), Some(ids[1]));

    driver.send(Message::SetSelection(vec![ids[2]]));
    driver.shortcut("<Alt>Up");
    assert_eq!(queued_ids(&driver), [ids[0], ids[2], ids[1]]);

    driver.shortcut("Delete");
    assert_eq!(queued_ids(&driver), [ids[0], ids[1]]);

    driver.shortcut("<Control>l");
    assert!(driver.shows("Clear Playlist?"));
    driver.press("Clear");
    assert!(driver.with(|p| p.queue.is_empty()));
    driver.shortcut("<Control>z");
    assert_eq!(queued_ids(&driver), [ids[0], ids[1]]);

    let mut expected = 0.5_f32;
    for (key, step) in [
        ("equal", 0.05_f32),
        ("plus", 0.05),
        ("KP_Add", 0.05),
        ("<Control>Up", 0.05),
        ("minus", -0.05),
        ("KP_Subtract", -0.05),
        ("<Control>Down", -0.05),
    ] {
        driver.shortcut(key);
        expected += step;
        let volume = driver.with(|p| p.volume);
        assert!(
            (volume - expected).abs() < 1e-4,
            "{key} should set volume {expected}, got {volume}"
        );
    }
}

#[test]
fn chosen_rows_drag_as_one_block_while_choosing_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = docked_playlist(dir.path(), 4);
    driver.press("Select Tracks");
    driver.send(Message::ToggleTrackSelected(ids[0]));
    driver.send(Message::ToggleTrackSelected(ids[2]));
    let rows = PlaylistRows::of(&driver);
    let handle_x = rows.handle_x(true);

    driver.pointer_move(handle_x, rows.y(0));
    driver.pointer_down(handle_x, rows.y(0));
    driver.pointer_move(handle_x, rows.y(0) + 12.0);
    assert_eq!(
        driver.with(|p| p.reorder.dragging_items().to_vec()),
        [ids[0], ids[2]]
    );
    assert!(!driver.with(|p| p.queue.shuffle()));
    driver.pointer_move(handle_x, rows.below_last());
    driver.pointer_up();

    assert_eq!(queued_ids(&driver), [ids[1], ids[3], ids[0], ids[2]]);
    assert_eq!(current_id(&driver), Some(ids[0]));
}

#[test]
fn emptying_the_playlist_leaves_choosing_mode() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = docked_playlist(dir.path(), 2);

    // Clearing the playlist exits choosing mode cleanly.
    driver.press("Select Tracks");
    assert!(driver.with(|p| p.selecting));
    assert!(driver.shows("0 Selected"));
    assert!(driver.shows("Done"));

    driver.press("Clear Playlist");
    assert!(driver.shows("Clear Playlist?"));
    driver.press("Clear");
    assert!(driver.with(|p| p.queue.is_empty()));
    assert!(!driver.with(|p| p.selecting));
    assert!(!driver.shows("0 Selected"));
    assert!(!driver.shows("Done"));
    assert!(driver.shows("Playlist"));

    // Choosing mode cannot be enabled on an empty playlist.
    driver.send(Message::SetSelecting(true));
    assert!(!driver.with(|p| p.selecting));

    // Removing the last tracks via the action pill exits choosing mode too.
    driver.shortcut("<Control>z");
    assert_eq!(driver.with(|p| p.queue.len()), 2);
    driver.press("Select Tracks");
    driver.send(Message::SelectAllTracks);
    assert!(driver.shows("2 Selected"));
    driver.press("Remove");
    assert!(driver.shows("Remove 2 Tracks?"));
    driver.press("Remove");
    assert!(driver.with(|p| p.queue.is_empty()));
    assert!(!driver.with(|p| p.selecting));
    assert!(!driver.shows("0 Selected"));
    assert!(!driver.shows("Done"));
    assert!(driver.shows("Playlist"));

    // Clearing a detached playlist while choosing also exits choosing mode.
    let reloaded = super::write_wav(dir.path(), "03-reloaded.wav", 1);
    driver.send(Message::OpenPaths {
        paths: vec![reloaded],
        replace: true,
    });
    driver.run_until("reloaded track queued", |d| d.with(|p| p.queue.len() == 1));
    driver.press("Detach Playlist");
    driver.press("Select Tracks");
    assert!(driver.with(|p| p.selecting));
    driver.press("Clear Playlist");
    assert!(driver.shows("Clear Playlist?"));
    driver.press("Clear");
    assert!(!driver.with(|p| p.selecting));
    assert!(!driver.shows("0 Selected"));
    assert!(!driver.shows("Done"));
}

#[test]
fn undo_dismisses_the_playlist_cleared_toast() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = docked_playlist(dir.path(), 2);

    driver.press("Clear Playlist");
    assert!(driver.shows("Clear Playlist?"));
    assert!(!driver.shows("Playlist cleared"));
    driver.press("Clear");
    assert!(driver.shows("Playlist cleared"), "{:?}", driver.texts());

    driver.shortcut("<Control>z");
    assert_eq!(queued_ids(&driver), ids);
    assert!(
        !driver.shows("Playlist cleared"),
        "stale cleared toast stayed visible after Ctrl+Z: {:?}",
        driver.texts()
    );

    // Clicking the toast's Undo button also restores and dismisses it.
    driver.press("Clear Playlist");
    driver.press("Clear");
    assert!(driver.shows("Playlist cleared"));
    driver.press("Undo");
    assert_eq!(queued_ids(&driver), ids);
    assert!(!driver.shows("Playlist cleared"));

    // Dismissing the toast explicitly hides it without changing the playlist.
    driver.press("Clear Playlist");
    driver.press("Clear");
    assert!(driver.shows("Playlist cleared"));
    driver.send(Message::DismissUndoToast);
    assert!(!driver.shows("Playlist cleared"));
    assert!(driver.with(|p| p.queue.is_empty()));

    // Clearing in a detached playlist window shows the confirm & toast and Ctrl+Z clears it.
    driver.shortcut("<Control>z");
    driver.press("Detach Playlist");
    driver.press("Clear Playlist");
    assert!(driver.shows("Clear Playlist?"));
    driver.press("Clear");
    assert!(driver.shows("Playlist cleared"));
    driver.focus("Attach Playlist");
    driver.shortcut("<Control>z");
    assert_eq!(queued_ids(&driver), ids);
    assert!(!driver.shows("Playlist cleared"));
}

#[test]
fn clear_queue_requires_confirmation_and_escape_or_cancel_keeps_playlist() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = docked_playlist(dir.path(), 3);

    driver.shortcut("<Control>l");
    assert!(driver.shows("Clear Playlist?"));
    assert!(driver.shows(
        "Remove 3 tracks from the playlist? Playback will stop. You can undo this before quitting."
    ));
    assert_eq!(queued_ids(&driver), ids);
    assert!(!driver.shows("Playlist cleared"));

    driver.shortcut("Escape");
    assert!(!driver.shows("Clear Playlist?"));
    assert_eq!(queued_ids(&driver), ids);

    driver.press("Clear Playlist");
    assert!(driver.shows("Clear Playlist?"));
    driver.press("Cancel");
    assert!(!driver.shows("Clear Playlist?"));
    assert_eq!(queued_ids(&driver), ids);

    driver.press("Clear Playlist");
    driver.press("Clear");
    assert!(driver.with(|p| p.queue.is_empty()));
    assert!(driver.shows("Playlist cleared"));
    driver.shortcut("<Control>z");
    assert_eq!(queued_ids(&driver), ids);
}

#[test]
fn bulk_remove_requires_confirmation_and_all_removals_are_undoable() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = docked_playlist(dir.path(), 4);

    // Single-track removal is instant and undoable with Ctrl+Z.
    driver.send(Message::SetSelection(vec![ids[3]]));
    driver.shortcut("Delete");
    assert!(!driver.shows("Remove 1 Tracks?"));
    assert_eq!(queued_ids(&driver), [ids[0], ids[1], ids[2]]);
    driver.shortcut("<Control>z");
    assert_eq!(queued_ids(&driver), ids);

    // Bulk removal (>= 2) asks confirmation, Cancel preserves queue, confirm is undoable.
    driver.send(Message::SetSelection(vec![ids[0], ids[1], ids[2]]));
    driver.shortcut("Delete");
    assert!(driver.shows("Remove 3 Tracks?"));
    assert_eq!(queued_ids(&driver), ids);
    driver.press("Cancel");
    assert!(!driver.shows("Remove 3 Tracks?"));
    assert_eq!(queued_ids(&driver), ids);

    driver.shortcut("Delete");
    driver.press("Remove");
    assert_eq!(queued_ids(&driver), [ids[3]]);
    driver.shortcut("<Control>z");
    assert_eq!(queued_ids(&driver), ids);
}

#[test]
fn hidden_playlist_exits_selecting_and_ignores_playlist_editing_shortcuts() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = docked_playlist(dir.path(), 3);

    driver.press("Select Tracks");
    driver.send(Message::ToggleTrackSelected(ids[0]));
    assert!(driver.with(|p| p.selecting));
    assert_eq!(selected(&driver), [ids[0]]);

    // Hiding the playlist clears selecting mode and selection.
    driver.shortcut("F8");
    assert!(!driver.with(|p| p.playlist_visible));
    assert!(!driver.with(|p| p.selecting));
    assert_eq!(selected(&driver), [] as [u64; 0]);

    // Selection and Delete shortcuts do not mutate a hidden playlist.
    driver.shortcut("Down");
    assert_eq!(selected(&driver), [] as [u64; 0]);
    driver.send(Message::SetSelection(vec![ids[0]]));
    driver.shortcut("Delete");
    assert_eq!(queued_ids(&driver), ids);
}

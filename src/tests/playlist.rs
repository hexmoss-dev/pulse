use std::path::Path;

use meridian_toolkit::{Modifiers, Placed, row_height, testing::AppDriver};

use super::{new_driver_sized, queued_ids};
use crate::{Message, OpenOrigin, Pulse, ui};

fn large_docked_playlist(dir: &Path, count: usize) -> (AppDriver<Pulse>, Vec<u64>) {
    let paths: Vec<_> = (1..=count)
        .map(|i| dir.join(format!("{i:04}-track.wav")))
        .collect();
    let mut driver = new_driver_sized(dir, 360.0, 720.0);
    driver.send(Message::CollectedPaths {
        generation: 0,
        paths,
        replace: true,
        origin: OpenOrigin::External,
    });
    driver.run_until("large queue loaded", |d| d.with(|p| p.queue.len() == count));
    driver.with(|p| {
        p.test_rows_built.set(0);
        p.test_row_places.borrow_mut().clear();
    });
    driver.shortcut("F8");
    driver.settle();
    let ids = queued_ids(&driver);
    (driver, ids)
}

fn row_place(driver: &AppDriver<Pulse>, id: u64) -> Placed {
    driver
        .with(|p| p.test_row_places.borrow().get(&id).copied())
        .unwrap_or_else(|| panic!("row {id} was not laid out"))
}

fn handle_x(row: Placed, choosing: bool) -> f32 {
    let check = if choosing { 28.0 } else { 0.0 };
    row.x + 20.0 + check
}

#[test]
fn virtualized_large_playlist_materializes_only_visible_rows_and_tracks_scrolling() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = large_docked_playlist(dir.path(), 600);

    let initial_built = driver.with(|p| p.test_rows_built.get());
    assert!(
        initial_built > 0 && initial_built < 40,
        "expected virtualized 600-track playlist to build only visible rows, built {initial_built}"
    );
    assert!(driver.shows("0002-track"));
    assert!(
        !driver.shows("0500-track"),
        "off-screen track 500 must not be materialized"
    );

    let first_row = row_place(&driver, ids[0]);
    assert!(
        (first_row.height - row_height()).abs() <= 4.0,
        "track row height {} drifted from row_height() {}",
        first_row.height,
        row_height()
    );

    // Deep scroll materializes rows far down the 600-track queue without building all 600.
    driver.with(|p| {
        p.test_rows_built.set(0);
        p.test_row_places.borrow_mut().clear();
    });
    driver.scroll_in("0002-track", 10_000.0);
    let scroll_built = driver.with(|p| p.test_rows_built.get());
    assert!(
        scroll_built > 0 && scroll_built < 40,
        "deep scroll must materialize only the visible window, built {scroll_built}"
    );
    assert!(
        !driver.shows("0002-track"),
        "non-current early row 0002-track must unmaterialize after deep scroll"
    );
    let deep_visible = driver.with(|p| {
        p.test_row_places
            .borrow()
            .keys()
            .filter_map(|&id| p.queue.index_of(id))
            .any(|idx| idx > 150)
    });
    assert!(
        deep_visible,
        "deep scroll must materialize tracks past index 150"
    );

    // Detaching the 600-track playlist stays virtualized in the separate window too.
    driver.with(|p| p.test_rows_built.set(0));
    driver.press("Detach Playlist");
    let detached_built = driver.with(|p| p.test_rows_built.get());
    assert!(
        detached_built < 40,
        "detached 600-track playlist must remain virtualized, built {detached_built}"
    );
}

#[test]
fn virtualized_large_playlist_handles_selection_and_select_tracks_mode() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = large_docked_playlist(dir.path(), 600);

    driver.with(|p| p.test_rows_built.set(0));
    let third_row = row_place(&driver, ids[2]);
    driver.click_at(
        third_row.x + third_row.width / 2.0,
        third_row.y + third_row.height / 2.0,
    );
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), [ids[2]]);
    driver.send(ui::pressed_with(
        ids[0],
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    ));
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), [ids[0], ids[2]]);
    driver.send(ui::pressed_with(
        ids[3],
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    ));
    assert_eq!(
        driver.with(|p| p.selected_ids().to_vec()),
        [ids[0], ids[1], ids[2], ids[3]]
    );

    let second_row = row_place(&driver, ids[1]);
    driver.click_at(
        second_row.x + second_row.width / 2.0,
        second_row.y + second_row.height / 2.0,
    );
    driver.click_at(
        second_row.x + second_row.width / 2.0,
        second_row.y + second_row.height / 2.0,
    );
    assert_eq!(
        driver.with(|p| p.queue.current().map(|item| item.id)),
        Some(ids[1])
    );
    let interaction_built = driver.with(|p| p.test_rows_built.get());
    assert!(
        interaction_built < 120,
        "selection and play clicks should stay virtualized, built {interaction_built}"
    );

    driver.with(|p| p.test_rows_built.set(0));
    driver.press("Select Tracks");
    assert!(driver.shows("Done"));
    let selecting_built = driver.with(|p| p.test_rows_built.get());
    assert!(
        selecting_built > 0 && selecting_built < 40,
        "Select Tracks mode must remain virtualized, built {selecting_built}"
    );
    driver.press("Done");
    assert!(!driver.with(|p| p.selecting));
}

#[test]
fn virtualized_large_playlist_supports_single_and_multi_row_block_drag_reorder() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = large_docked_playlist(dir.path(), 600);

    // Single-row drag at top of 600-track queue.
    driver.with(|p| p.test_rows_built.set(0));
    let first_row = row_place(&driver, ids[0]);
    let third_row = row_place(&driver, ids[2]);
    let grab_x = handle_x(first_row, false);
    driver.pointer_move(grab_x, first_row.y + first_row.height / 2.0);
    driver.pointer_down(grab_x, first_row.y + first_row.height / 2.0);
    driver.pointer_move(grab_x, first_row.y + first_row.height / 2.0 + 12.0);
    assert_eq!(driver.with(|p| p.reorder.dragging().copied()), Some(ids[0]));
    driver.pointer_move(grab_x, third_row.y + third_row.height * 0.75);
    driver.pointer_up();
    assert_eq!(
        &queued_ids(&driver)[..4],
        &[ids[1], ids[2], ids[0], ids[3]],
        "single-row drag in 600-track virtualized list should move row 0 after row 2"
    );
    assert_eq!(
        driver.with(|p| p.queue.current().map(|item| item.id)),
        Some(ids[0])
    );
    let single_drag_built = driver.with(|p| p.test_rows_built.get());
    assert!(
        single_drag_built < 120,
        "single-row drag must never materialize full 600-row list, built {single_drag_built}"
    );

    // Multi-row block drag in Select Tracks mode.
    driver.press("Select Tracks");
    driver.send(Message::ToggleTrackSelected(ids[1]));
    driver.send(Message::ToggleTrackSelected(ids[0]));
    driver.with(|p| p.test_rows_built.set(0));
    let sel_first = row_place(&driver, ids[1]);
    let slot_after_id4 = row_place(&driver, ids[3]);
    let choosing_x = handle_x(sel_first, true);
    driver.pointer_move(choosing_x, sel_first.y + sel_first.height / 2.0);
    driver.pointer_down(choosing_x, sel_first.y + sel_first.height / 2.0);
    driver.pointer_move(choosing_x, sel_first.y + sel_first.height / 2.0 + 12.0);
    assert_eq!(
        driver.with(|p| p.reorder.dragging_items().to_vec()),
        [ids[1], ids[0]]
    );
    driver.pointer_move(choosing_x, slot_after_id4.y + slot_after_id4.height * 0.5);
    driver.pointer_up();
    assert_eq!(
        &queued_ids(&driver)[..5],
        &[ids[2], ids[3], ids[4], ids[1], ids[0]],
        "multi-row block drag must move selected rows contiguously"
    );
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), [ids[1], ids[0]]);
    assert_eq!(
        driver.with(|p| p.queue.current().map(|item| item.id)),
        Some(ids[0])
    );
    let multi_drag_built = driver.with(|p| p.test_rows_built.get());
    assert!(
        multi_drag_built < 120,
        "multi-row drag must stay virtualized, built {multi_drag_built}"
    );
}

#[test]
fn virtualized_large_playlist_supports_deep_scroll_drag_reorder() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _ids) = large_docked_playlist(dir.path(), 600);

    driver.with(|p| {
        p.test_rows_built.set(0);
        p.test_row_places.borrow_mut().clear();
    });
    driver.scroll(10_000.0);
    let deck_bottom = driver.with(|p| {
        let deck = p.test_places["deck"];
        deck.y + deck.height
    });
    let visible_id = driver.with(|p| {
        let places = p.test_row_places.borrow();
        p.queue
            .ids()
            .iter()
            .copied()
            .find(|id| {
                places.get(id).is_some_and(|at| {
                    let mid = at.y + at.height / 2.0;
                    mid > deck_bottom + 72.0 && mid < 560.0
                })
            })
            .expect("visible row after deep scroll")
    });
    let from_idx = driver.with(|p| p.queue.index_of(visible_id).expect("from idx"));
    assert!(
        from_idx > 150,
        "expected deep-scrolled visible row > 150, got {from_idx}"
    );
    let target_id = driver.with(|p| p.queue.ids()[from_idx + 2]);
    let from_place = row_place(&driver, visible_id);
    let target_place = row_place(&driver, target_id);
    let grab_x = handle_x(from_place, false);
    driver.pointer_move(grab_x, from_place.y + from_place.height / 2.0);
    driver.pointer_down(grab_x, from_place.y + from_place.height / 2.0);
    driver.pointer_move(grab_x, from_place.y + from_place.height / 2.0 + 12.0);
    assert_eq!(
        driver.with(|p| p.reorder.dragging().copied()),
        Some(visible_id),
        "deep-scroll handle grab must hit exact row {visible_id}"
    );
    driver.pointer_move(grab_x, target_place.y + target_place.height * 0.75);
    driver.pointer_up();

    let new_from = driver.with(|p| p.queue.index_of(visible_id).expect("new from"));
    let new_to = driver.with(|p| p.queue.index_of(target_id).expect("new to"));
    assert!(
        new_from > new_to,
        "deep-scrolled row {visible_id} (now {new_from}) should land below {target_id} (now {new_to})"
    );
    let deep_drag_built = driver.with(|p| p.test_rows_built.get());
    assert!(
        deep_drag_built < 160,
        "deep scroll + drag must stay virtualized, built {deep_drag_built}"
    );
}

#[test]
fn virtualized_playlist_preserves_focus_and_selection_without_cloning_items_on_track_switch() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = large_docked_playlist(dir.path(), 500);

    // Switching active tracks keeps queue.revision() steady so the memoized item vector is reused.
    let rev_before = driver.with(|p| p.queue.revision());
    driver.send(Message::SelectTrack(ids[3]));
    assert_eq!(
        driver.with(|p| p.queue.current().map(|item| item.id)),
        Some(ids[3])
    );
    driver.send(Message::Next);
    assert_eq!(
        driver.with(|p| p.queue.current().map(|item| item.id)),
        Some(ids[4])
    );
    driver.send(Message::Previous);
    assert_eq!(
        driver.with(|p| p.queue.current().map(|item| item.id)),
        Some(ids[3])
    );
    assert_eq!(
        driver.with(|p| p.queue.revision()),
        rev_before,
        "track cursor changes must not bump queue item revision"
    );

    // Keyboard focus and selection stay intact across reorders in virtualized Select Tracks mode.
    driver.press("Select Tracks");
    driver.send(Message::ToggleTrackSelected(ids[1]));
    driver.send(Message::ToggleTrackSelected(ids[3]));
    driver.focus("0002-track");
    assert_eq!(driver.focused().as_deref(), Some("0002-track"));

    driver.send(Message::MoveTrack(ids[1], -1));
    assert_eq!(&queued_ids(&driver)[..4], &[ids[1], ids[0], ids[2], ids[3]]);
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), [ids[1], ids[3]]);
    assert_eq!(
        driver.focused().as_deref(),
        Some("0002-track"),
        "focus must remain on 0002-track after reordering inside lazy_card"
    );

    // Drag-reordering another row preserves focus on 0002-track and visual selection order.
    let moved_row = row_place(&driver, ids[2]);
    let before_row = row_place(&driver, ids[0]);
    let grab_x = handle_x(moved_row, true);
    driver.pointer_move(grab_x, moved_row.y + moved_row.height / 2.0);
    driver.pointer_down(grab_x, moved_row.y + moved_row.height / 2.0);
    driver.pointer_move(grab_x, moved_row.y + moved_row.height / 2.0 - 12.0);
    driver.pointer_move(grab_x, before_row.y + before_row.height * 0.25);
    driver.pointer_up();
    assert_eq!(&queued_ids(&driver)[..4], &[ids[1], ids[2], ids[0], ids[3]]);
    assert_eq!(driver.with(|p| p.selected_ids().to_vec()), [ids[1], ids[3]]);
    assert_eq!(
        driver.focused().as_deref(),
        Some("0002-track"),
        "focus must survive pointer drag reorder of a sibling row"
    );
}

#[test]
fn docked_playlist_selection_pill_floats_over_scrolled_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = large_docked_playlist(dir.path(), 30);

    let deck_before = driver.with(|p| p.test_places["deck"]);
    driver.press("Select Tracks");
    driver.settle();
    assert!(driver.with(|p| p.selecting));
    assert!(driver.shows("Done"));

    let deck_after = driver.with(|p| p.test_places["deck"]);
    let toolbar_h = driver.with(|p| p.toolbar_height.get());
    assert!(
        (deck_after.y - toolbar_h).abs() <= 0.5
            && (deck_after.y - deck_before.y).abs() <= 0.5
            && (deck_after.height - deck_before.height).abs() <= 0.5,
        "deck geometry shifted under selection pill: before={deck_before:?}, after={deck_after:?}, toolbar_h={toolbar_h}"
    );

    let scroller = driver.with(|p| p.test_places["docked-scroller"]);
    assert!(
        scroller.y + scroller.height >= 720.0 - 0.5,
        "docked scroller {scroller:?} clipped above the selection pill instead of filling to the window bottom"
    );

    // Mid-list rows flow behind the floating bottom pill region without mounting a toolbar band.
    driver.with(|p| p.test_row_places.borrow_mut().clear());
    driver.scroll(120.0);
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "docked playlist scroll must not mount toolbar scrolled-header-band"
    );
    let extends_behind_pill = driver.with(|p| {
        p.test_row_places
            .borrow()
            .values()
            .any(|at| at.y + at.height > 720.0 - 80.0)
    });
    assert!(
        extends_behind_pill,
        "scrolled tracks must flow into the bottom region behind the floating selection pill"
    );

    // Scrolling to the end clears the last row above the floating action pill.
    let pill = driver
        .drawn_background_of_key("pill")
        .expect("selection action pill background drawn");
    driver.with(|p| p.test_row_places.borrow_mut().clear());
    driver.scroll(10_000.0);
    let last_row = row_place(&driver, ids[29]);
    assert!(
        last_row.y + last_row.height <= pill.rect.y + 0.5,
        "last track {last_row:?} stayed obscured behind selection pill {:?}",
        pill.rect
    );
}

#[test]
fn playing_track_scroll_offset_centers_target_and_clamps_to_bounds() {
    use meridian_toolkit::ScrollBounds;

    assert_eq!(ui::playing_track_scroll_offset(0, 0, None, 12.0), 0.0);
    assert_eq!(ui::playing_track_scroll_offset(0, 200, None, 12.0), 0.0);

    // Fallback without measured bounds uses the virtualized slot stride.
    let unmeasured = ui::playing_track_scroll_offset(10, 200, None, 12.0);
    assert!(
        unmeasured > 400.0 && unmeasured < 600.0,
        "expected unmeasured offset for index 10 around ~480-490 px, got {unmeasured}"
    );

    // With measured ScrollBounds (100 rows * 50 px = 5000 px card + 12 px bottom inset).
    let bounds = ScrollBounds::default()
        .viewport(400.0)
        .content(5012.0)
        .max_offset(4612.0);
    // Row 50 center = 50.5 * 50 = 2525; usable viewport = 400 - 12 = 388 => 2525 - 194 = 2331.
    let centered = ui::playing_track_scroll_offset(50, 100, Some(bounds), 12.0);
    assert!(
        (centered - 2331.0).abs() <= 0.5,
        "expected centered offset 2331.0, got {centered}"
    );

    // Larger bottom clearance shifts the unobstructed viewport center upward.
    let pill_bounds = ScrollBounds::default()
        .viewport(400.0)
        .content(5114.0)
        .max_offset(4714.0);
    // Usable viewport = 400 - 114 = 286 => 2525 - 143 = 2382.
    let with_pill = ui::playing_track_scroll_offset(50, 100, Some(pill_bounds), 114.0);
    assert!(
        (with_pill - 2382.0).abs() <= 0.5,
        "expected pill-adjusted centered offset 2382.0, got {with_pill}"
    );

    // Last row clamps cleanly to max_offset instead of overshooting.
    let last = ui::playing_track_scroll_offset(99, 100, Some(bounds), 12.0);
    assert!(
        (last - 4612.0).abs() <= 0.5,
        "expected clamped 4612.0, got {last}"
    );
}

#[test]
fn jump_to_current_track_scrolls_docked_and_detached_views_and_disables_when_idle() {
    let empty_dir = tempfile::tempdir().unwrap();

    // Idle empty playlist shows Jump to Current Track disabled and ignores ScrollToCurrentTrack.
    let mut empty_driver = new_driver_sized(empty_dir.path(), 360.0, 720.0);
    empty_driver.shortcut("F8");
    empty_driver.settle();
    assert!(empty_driver.shows("Jump to Current Track"));
    empty_driver.send(Message::ScrollToCurrentTrack);
    assert_eq!(empty_driver.with(|p| p.scroll_request_seq), 0);
    assert_eq!(empty_driver.with(|p| p.docked_scroll_request), None);

    // Large docked playlist: activate track 300 while scrolled at top, then press jump button.
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = large_docked_playlist(dir.path(), 600);
    driver.send(Message::SelectTrack(ids[300]));
    driver.settle();
    assert!(
        !driver.with(|p| p.test_row_places.borrow().contains_key(&ids[300])),
        "track 300 row must start off-screen before jumping"
    );

    driver.with(|p| p.test_row_places.borrow_mut().clear());
    driver.press("Jump to Current Track");
    driver.settle();
    assert_eq!(driver.with(|p| p.scroll_request_seq), 1);
    assert_eq!(driver.with(|p| p.docked_scroll_request), Some(1));
    let scroller = driver.with(|p| p.test_places["docked-scroller"]);
    let bounds = driver.with(|p| p.docked_scroll_bounds);
    let jumped_row = row_place(&driver, ids[300]);
    assert!(
        jumped_row.y >= scroller.y - 0.5
            && jumped_row.y + jumped_row.height <= scroller.y + scroller.height + 0.5,
        "docked jump left active track {jumped_row:?} outside viewport {scroller:?}; bounds={bounds:?}"
    );

    // Scrolling away and pressing Jump to Current Track again bumps generation and returns to it.
    driver.with(|p| p.test_row_places.borrow_mut().clear());
    driver.scroll(-20_000.0);
    driver.settle();
    assert!(!driver.with(|p| p.test_row_places.borrow().contains_key(&ids[300])));
    driver.with(|p| p.test_row_places.borrow_mut().clear());
    driver.press("Jump to Current Track");
    driver.settle();
    assert_eq!(driver.with(|p| p.scroll_request_seq), 2);
    assert_eq!(driver.with(|p| p.docked_scroll_request), Some(2));
    let jumped_again = row_place(&driver, ids[300]);
    assert!(
        jumped_again.y >= scroller.y - 0.5
            && jumped_again.y + jumped_again.height <= scroller.y + scroller.height + 0.5,
        "second docked jump left active track {jumped_again:?} outside viewport {scroller:?}"
    );

    // Detaching clears docked request without leaking a stale scroll to the detached window.
    driver.with(|p| p.test_row_places.borrow_mut().clear());
    driver.press("Detach Playlist");
    driver.settle();
    assert_eq!(driver.with(|p| p.docked_scroll_request), None);
    assert_eq!(driver.with(|p| p.detached_scroll_request), None);
    assert!(driver.shows("Jump to Current Track"));
    assert!(
        !driver.with(|p| p.test_row_places.borrow().contains_key(&ids[300])),
        "newly detached playlist starts at top without stale docked jump"
    );

    driver.with(|p| p.test_row_places.borrow_mut().clear());
    driver.press("Jump to Current Track");
    driver.settle();
    assert_eq!(driver.with(|p| p.scroll_request_seq), 3);
    assert_eq!(driver.with(|p| p.detached_scroll_request), Some(3));
    let detached_scroller = driver.with(|p| p.test_places["playlist-scroller"]);
    let detached_row = row_place(&driver, ids[300]);
    assert!(
        detached_row.y >= detached_scroller.y - 0.5
            && detached_row.y + detached_row.height
                <= detached_scroller.y + detached_scroller.height + 0.5,
        "detached jump left active track {detached_row:?} outside viewport {detached_scroller:?}"
    );

    // Clearing the queue resets scroll requests and disables jumping when idle.
    driver.press("Clear Playlist");
    driver.press("Clear");
    driver.settle();
    assert_eq!(driver.with(|p| p.detached_scroll_request), None);
    driver.send(Message::ScrollToCurrentTrack);
    assert_eq!(driver.with(|p| p.scroll_request_seq), 3);
}

fn number_place(driver: &AppDriver<Pulse>, id: u64) -> Placed {
    driver
        .with(|p| p.test_number_places.borrow().get(&id).copied())
        .unwrap_or_else(|| panic!("track number for row {id} was not laid out"))
}

fn title_place(driver: &AppDriver<Pulse>, id: u64) -> Placed {
    driver
        .with(|p| p.test_title_places.borrow().get(&id).copied())
        .unwrap_or_else(|| panic!("title column for row {id} was not laid out"))
}

fn assert_playlist_numbering(driver: &AppDriver<Pulse>, expected: &[(&str, &str)]) {
    let texts = driver.texts();
    let count_label = format!("{} tracks", expected.len());
    let start = texts
        .iter()
        .position(|text| text == &count_label)
        .unwrap_or_else(|| panic!("missing count label {count_label:?} in {texts:?}"));
    let playlist_texts = &texts[start + 1..];
    let mut cursor = 0;
    for &(number, title) in expected {
        let rel = playlist_texts[cursor..]
            .windows(2)
            .position(|pair| pair[0] == number && pair[1] == title)
            .unwrap_or_else(|| {
                panic!(
                    "missing ({number}, {title}) in playlist texts {:?}",
                    &playlist_texts[cursor..]
                )
            });
        cursor += rel + 2;
    }
}

fn assert_aligned_track_slot(
    driver: &AppDriver<Pulse>,
    id: u64,
    expected_num_width: f32,
    expected_title_x: f32,
    window_width: f32,
) {
    let row = row_place(driver, id);
    let num = number_place(driver, id);
    let title = title_place(driver, id);
    assert!(
        (num.width - expected_num_width).abs() <= 0.5,
        "row {id} number width {} drifted from fixed {expected_num_width}",
        num.width
    );
    assert!(
        (title.x - expected_title_x).abs() <= 0.5,
        "row {id} title x {} shifted from {expected_title_x}",
        title.x
    );
    assert!(
        num.x >= row.x
            && num.x + num.width < title.x
            && title.x + title.width <= window_width + 0.5,
        "row {id} slot geometry invalid: row={row:?} num={num:?} title={title:?}"
    );
}

#[test]
fn track_number_width_reserves_three_digits_and_widens_for_larger_queues() {
    let three_digit = ui::track_number_width(1);
    for count in [0, 1, 9, 10, 99, 100, 999] {
        assert_eq!(ui::track_number_width(count), three_digit);
    }
    let four_digit = ui::track_number_width(1_000);
    assert!(four_digit > three_digit);
    assert_eq!(ui::track_number_width(9_999), four_digit);
    assert!(ui::track_number_width(10_000) > four_digit);
}

fn drag_row_after(driver: &mut AppDriver<Pulse>, from_id: u64, after_id: u64) {
    let from = row_place(driver, from_id);
    let target = row_place(driver, after_id);
    let grab_x = handle_x(from, false);
    driver.pointer_move(grab_x, from.y + from.height / 2.0);
    driver.pointer_down(grab_x, from.y + from.height / 2.0);
    driver.pointer_move(grab_x, from.y + from.height / 2.0 + 12.0);
    driver.pointer_move(grab_x, target.y + target.height * 0.75);
    driver.pointer_up();
}

#[test]
fn playlist_rows_show_one_based_numbers_and_renumber_across_edits() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = large_docked_playlist(dir.path(), 4);
    let initial = [
        ("1", "0001-track"),
        ("2", "0002-track"),
        ("3", "0003-track"),
        ("4", "0004-track"),
    ];
    let after_move = [
        ("1", "0001-track"),
        ("2", "0002-track"),
        ("3", "0004-track"),
        ("4", "0003-track"),
    ];
    let after_drag = [
        ("1", "0002-track"),
        ("2", "0004-track"),
        ("3", "0001-track"),
        ("4", "0003-track"),
    ];
    let after_remove = [
        ("1", "0002-track"),
        ("2", "0001-track"),
        ("3", "0003-track"),
    ];

    assert_playlist_numbering(&driver, &initial);
    driver.send(Message::MoveTrack(ids[3], -1));
    assert_playlist_numbering(&driver, &after_move);

    drag_row_after(&mut driver, ids[0], ids[3]);
    assert_playlist_numbering(&driver, &after_drag);

    driver.send(Message::RemoveTrack(ids[3]));
    assert_playlist_numbering(&driver, &after_remove);
    assert!(!driver.shows("4"));

    driver.shortcut("<Control>z");
    assert_playlist_numbering(&driver, &after_drag);

    // Selection mode and detached playlist preserve 1-based numbers and aligned titles.
    driver.press("Select Tracks");
    let expected_w = ui::track_number_width(4);
    let select_title_x = title_place(&driver, ids[1]).x;
    for &id in &ids {
        assert_aligned_track_slot(&driver, id, expected_w, select_title_x, 360.0);
    }
    driver.press("Done");
    driver.press("Detach Playlist");
    assert_playlist_numbering(&driver, &after_drag);
}

#[test]
fn playlist_track_numbers_keep_titles_aligned_across_three_and_four_digit_queues() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = large_docked_playlist(dir.path(), 600);
    let width_3 = ui::track_number_width(600);
    let title_x_3 = title_place(&driver, ids[0]).x;
    assert_aligned_track_slot(&driver, ids[0], width_3, title_x_3, 360.0);
    assert_aligned_track_slot(&driver, ids[1], width_3, title_x_3, 360.0);

    // Jump to a 3-digit active track and verify bold active styling does not shift titles.
    driver.send(Message::SelectTrack(ids[299]));
    driver.with(|p| {
        p.test_row_places.borrow_mut().clear();
        p.test_number_places.borrow_mut().clear();
        p.test_title_places.borrow_mut().clear();
    });
    driver.press("Jump to Current Track");
    driver.settle();
    assert!(driver.shows("300"));
    assert_aligned_track_slot(&driver, ids[299], width_3, title_x_3, 360.0);
    assert_aligned_track_slot(&driver, ids[298], width_3, title_x_3, 360.0);

    // A 1,050-track playlist widens uniformly to 4 digits without shifting row 1 vs row 1005.
    let dir4 = tempfile::tempdir().unwrap();
    let (mut driver4, ids4) = large_docked_playlist(dir4.path(), 1_050);
    let width_4 = ui::track_number_width(1_050);
    let title_x_4 = title_place(&driver4, ids4[0]).x;
    assert_aligned_track_slot(&driver4, ids4[0], width_4, title_x_4, 360.0);

    driver4.send(Message::SelectTrack(ids4[1_004]));
    driver4.with(|p| {
        p.test_row_places.borrow_mut().clear();
        p.test_number_places.borrow_mut().clear();
        p.test_title_places.borrow_mut().clear();
    });
    driver4.press("Jump to Current Track");
    driver4.settle();
    assert!(driver4.shows("1005"));
    assert_aligned_track_slot(&driver4, ids4[1_004], width_4, title_x_4, 360.0);
    assert_aligned_track_slot(&driver4, ids4[1_003], width_4, title_x_4, 360.0);
}

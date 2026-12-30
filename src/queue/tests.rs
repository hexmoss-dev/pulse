use std::{
    fs::{self, OpenOptions},
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex, mpsc},
    thread,
};

use tracing_subscriber::layer::SubscriberExt;

use super::*;

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

fn shuffled_track_ids(queue: &Queue) -> Vec<u64> {
    let items = queue.items();
    queue
        .shuffle_order()
        .iter()
        .map(|&idx| items[idx].id)
        .collect()
}

fn assert_shuffle_valid(queue: &Queue) {
    assert!(
        is_valid_permutation(queue.shuffle_order(), queue.len()),
        "invalid shuffle_order {:?} for len {}",
        queue.shuffle_order(),
        queue.len()
    );
}

#[test]
fn append_select_remove_and_clear_update_current_cleanly() {
    let mut queue = Queue::new();
    let ids = queue.append(paths(&["a.flac", "b.flac", "c.flac"]));
    assert_eq!(queue.current_index(), Some(0));
    assert!(queue.select_id(ids[1]));
    assert_eq!(queue.current_index(), Some(1));

    // Removing an earlier item keeps current pointing at the same track.
    assert!(!queue.remove_id(ids[0]));
    assert_eq!(queue.current().map(|item| item.id), Some(ids[1]));

    // Removing the current item advances to the item now at that slot.
    assert!(queue.remove_id(ids[1]));
    assert_eq!(queue.current().map(|item| item.id), Some(ids[2]));

    queue.clear();
    assert!(queue.is_empty());
    assert_eq!(queue.current_index(), None);
}

#[test]
fn move_item_preserves_current_track_identity() {
    let mut queue = Queue::new();
    let ids = queue.append(paths(&["a.mp3", "b.mp3", "c.mp3", "d.mp3"]));
    queue.select_id(ids[1]);
    assert!(queue.move_item(1, 3));
    let order: Vec<u64> = queue.items().iter().map(|item| item.id).collect();
    assert_eq!(order, [ids[0], ids[2], ids[3], ids[1]]);
    assert_eq!(queue.current_index(), Some(3));
    assert_eq!(queue.current().map(|item| item.id), Some(ids[1]));
}

#[test]
fn move_ids_to_handles_contiguous_and_non_contiguous_blocks_with_shuffle() {
    let mut queue = Queue::new();
    let ids = queue.append(paths(&["a.mp3", "b.mp3", "c.mp3", "d.mp3", "e.mp3"]));
    queue.select_id(ids[2]);
    queue.set_shuffle_with_seed(true, 99);
    let expected_shuffle_ids = shuffled_track_ids(&queue);

    // Move non-contiguous [b, d] into slot 3 (end of remaining [a, c, e]).
    assert!(queue.move_ids_to(&[ids[3], ids[1]], 3));
    let order: Vec<u64> = queue.items().iter().map(|item| item.id).collect();
    assert_eq!(order, [ids[0], ids[2], ids[4], ids[1], ids[3]]);
    assert_eq!(queue.current().map(|item| item.id), Some(ids[2]));
    assert_shuffle_valid(&queue);
    assert_eq!(shuffled_track_ids(&queue), expected_shuffle_ids);

    // Move contiguous [b, d] back to slot 0.
    assert!(queue.move_ids_to(&[ids[1], ids[3]], 0));
    let order: Vec<u64> = queue.items().iter().map(|item| item.id).collect();
    assert_eq!(order, [ids[1], ids[3], ids[0], ids[2], ids[4]]);
    assert_eq!(queue.current().map(|item| item.id), Some(ids[2]));
    assert_shuffle_valid(&queue);
    assert_eq!(shuffled_track_ids(&queue), expected_shuffle_ids);

    // No-op move returns false.
    assert!(!queue.move_ids_to(&[ids[1], ids[3]], 0));
}

#[test]
fn shift_ids_by_moves_selected_items_within_bounds_and_preserves_shuffle() {
    let mut queue = Queue::new();
    let ids = queue.append(paths(&["a.mp3", "b.mp3", "c.mp3", "d.mp3", "e.mp3"]));
    queue.select_id(ids[1]);
    queue.set_shuffle_with_seed(true, 7);
    let expected_shuffle_ids = shuffled_track_ids(&queue);

    // Shift non-contiguous [b, d] up by 1 -> [b, a, d, c, e].
    assert!(queue.shift_ids_by(&[ids[1], ids[3]], -1));
    let order: Vec<u64> = queue.items().iter().map(|item| item.id).collect();
    assert_eq!(order, [ids[1], ids[0], ids[3], ids[2], ids[4]]);
    assert_eq!(queue.current().map(|item| item.id), Some(ids[1]));
    assert_shuffle_valid(&queue);
    assert_eq!(shuffled_track_ids(&queue), expected_shuffle_ids);

    // Shifting up again piles d behind b -> [b, d, a, c, e].
    assert!(queue.shift_ids_by(&[ids[1], ids[3]], -1));
    let order: Vec<u64> = queue.items().iter().map(|item| item.id).collect();
    assert_eq!(order, [ids[1], ids[3], ids[0], ids[2], ids[4]]);
    assert_shuffle_valid(&queue);
    assert_eq!(shuffled_track_ids(&queue), expected_shuffle_ids);

    // Both at top edge now -> no-op.
    assert!(!queue.shift_ids_by(&[ids[1], ids[3]], -1));

    // Shift down by 2 -> [a, c, b, d, e].
    assert!(queue.shift_ids_by(&[ids[1], ids[3]], 2));
    let order: Vec<u64> = queue.items().iter().map(|item| item.id).collect();
    assert_eq!(order, [ids[0], ids[2], ids[1], ids[3], ids[4]]);
    assert_eq!(queue.current().map(|item| item.id), Some(ids[1]));
    assert_shuffle_valid(&queue);
    assert_eq!(shuffled_track_ids(&queue), expected_shuffle_ids);
}

#[test]
fn remove_ids_preserves_current_and_shuffle_order_across_multi_remove() {
    let mut queue = Queue::new();
    let ids = queue.append(paths(&["1.mp3", "2.mp3", "3.mp3", "4.mp3", "5.mp3"]));
    queue.set_shuffle_with_seed(true, 42);
    let initial_shuffle_ids = shuffled_track_ids(&queue);

    // Advance to the second track in shuffle order, then remove both the first and second shuffled tracks.
    queue.advance_next(false);
    assert_eq!(
        queue.current().map(|item| item.id),
        Some(initial_shuffle_ids[1])
    );
    let expected_next_id = initial_shuffle_ids[2];

    assert!(queue.remove_ids(&[initial_shuffle_ids[0], initial_shuffle_ids[1]]));
    assert_eq!(queue.len(), 3);
    assert_eq!(queue.current().map(|item| item.id), Some(expected_next_id));
    assert_shuffle_valid(&queue);
    assert_eq!(shuffled_track_ids(&queue), &initial_shuffle_ids[2..]);

    // Removing an unknown ID is a no-op.
    assert!(!queue.remove_ids(&[999_999]));
    assert_eq!(queue.len(), 3);
    let _ = ids;
}

#[test]
fn repeat_modes_control_auto_advance_and_wrap() {
    let mut queue = Queue::new();
    queue.append(paths(&["1.flac", "2.flac"]));

    // Repeat Off stops at the end.
    assert_eq!(queue.advance_next(true), Some(1));
    assert_eq!(queue.advance_next(true), None);
    assert_eq!(queue.step_previous(), Some(0));
    assert_eq!(queue.step_previous(), None);

    // Repeat One repeats current on auto-advance, still steps manually.
    queue.set_repeat(RepeatMode::One);
    assert!(queue.can_go_next());
    assert!(!queue.can_go_previous());
    assert_eq!(queue.advance_next(true), Some(0));
    assert_eq!(queue.advance_next(false), Some(1));
    assert!(!queue.can_go_next());
    assert!(queue.can_go_previous());

    // Repeat Queue wraps both directions.
    queue.set_repeat(RepeatMode::Queue);
    assert!(queue.can_go_next());
    assert!(queue.can_go_previous());
    assert_eq!(queue.advance_next(true), Some(0));
    assert_eq!(queue.step_previous(), Some(1));
}

#[test]
fn single_track_disables_manual_step_while_preserving_auto_advance_repeat() {
    let mut queue = Queue::new();
    queue.append(paths(&["solo.flac"]));

    for shuffle in [false, true] {
        queue.set_shuffle_with_seed(shuffle, 13);
        for (mode, expected_auto) in [
            (RepeatMode::Off, None),
            (RepeatMode::One, Some(0)),
            (RepeatMode::Queue, Some(0)),
        ] {
            queue.set_repeat(mode);
            assert!(
                !queue.can_go_next(),
                "can_go_next must be false for 1 track (shuffle={shuffle}, repeat={mode:?})"
            );
            assert!(
                !queue.can_go_previous(),
                "can_go_previous must be false for 1 track (shuffle={shuffle}, repeat={mode:?})"
            );
            assert_eq!(queue.advance_next(false), None);
            assert_eq!(queue.step_previous(), None);
            assert_eq!(queue.current_index(), Some(0));
            assert_eq!(queue.advance_next(true), expected_auto);
            assert_eq!(queue.current_index(), Some(0));
        }
    }
}

#[test]
fn removing_current_track_under_shuffle_advances_in_shuffle_order() {
    let mut queue = Queue::new();
    let ids = queue.append(paths(&["1.mp3", "2.mp3", "3.mp3", "4.mp3", "5.mp3"]));
    queue.set_shuffle_with_seed(true, 42);
    let expected_next = queue.index_at_order(1).expect("second shuffled slot");
    assert!(queue.remove_id(ids[0]));
    let expected_after = expected_next - 1;
    assert_eq!(queue.current_index(), Some(expected_after));
}

#[test]
fn shuffle_keeps_current_track_first_and_visits_every_track_once() {
    let mut queue = Queue::new();
    queue.append(paths(&["1.mp3", "2.mp3", "3.mp3", "4.mp3", "5.mp3"]));
    queue.set_shuffle_with_seed(true, 42);

    let mut visited = vec![queue.current_index().unwrap()];
    while let Some(next) = queue.advance_next(true) {
        visited.push(next);
    }
    assert_eq!(visited[0], 0);
    visited.sort_unstable();
    assert_eq!(visited, [0, 1, 2, 3, 4]);
}

#[test]
fn persistence_roundtrips_existing_files_and_filters_missing_ones() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.flac");
    let b = dir.path().join("b.flac");
    let missing = dir.path().join("gone.flac");
    fs::write(&a, b"").unwrap();
    fs::write(&b, b"").unwrap();

    let state_file = dir.path().join("state.json");
    let saved = PersistedState {
        paths: vec![a.clone(), missing, b.clone()],
        current: Some(2),
        position_ms: 12_500,
        shuffle: true,
        repeat: RepeatMode::Queue,
        volume: 0.75,
        muted: true,
        playlist_visible: true,
        playlist_detached: true,
        expanded_height: Some(640),
    };
    save_state(&state_file, &saved);

    let loaded = load_state(&state_file).expect("state loads");
    assert_eq!(loaded, saved);

    let mut restored = Queue::new();
    restored.restore_unchecked(&loaded);
    let pairs: Vec<(u64, PathBuf)> = restored
        .items()
        .iter()
        .map(|item| (item.id, item.path.clone()))
        .collect();
    let missing = Queue::find_unavailable_ids(&pairs);
    restored.remove_ids(&missing);
    assert_eq!(restored.len(), 2);
    assert_eq!(restored.current().map(|item| item.path.clone()), Some(b));
    assert!(restored.shuffle());
    assert_eq!(restored.repeat(), RepeatMode::Queue);
}

#[test]
fn legacy_state_json_without_playlist_fields_loads_with_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let state_file = dir.path().join("legacy-state.json");
    fs::write(
        &state_file,
        r#"{
            "paths": [],
            "current": null,
            "position_ms": 0,
            "shuffle": false,
            "repeat": "Off",
            "volume": 0.9,
            "muted": false
        }"#,
    )
    .unwrap();

    let loaded = load_state(&state_file).expect("legacy state parses");
    assert!(!loaded.playlist_visible);
    assert!(!loaded.playlist_detached);
    assert_eq!(loaded.expanded_height, None);
    assert!((loaded.volume - 0.9).abs() < 1e-4);
}

struct MessageVisitor(String);

impl tracing::field::Visit for MessageVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

struct CaptureWarnings(Arc<Mutex<Vec<String>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for CaptureWarnings {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        if *event.metadata().level() != tracing::Level::WARN {
            return;
        }
        let mut visitor = MessageVisitor(String::new());
        event.record(&mut visitor);
        self.0.lock().unwrap().push(visitor.0);
    }
}

#[test]
fn restore_warns_for_each_missing_or_unreadable_file_and_remaps_current() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.flac");
    let b = dir.path().join("b.flac");
    let missing = dir.path().join("missing.flac");
    let directory_entry = dir.path().join("not-a-file");
    fs::write(&a, b"").unwrap();
    fs::write(&b, b"").unwrap();
    fs::create_dir(&directory_entry).unwrap();

    let warnings = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::registry().with(CaptureWarnings(Arc::clone(&warnings)));

    let saved = PersistedState {
        paths: vec![
            a.clone(),
            missing.clone(),
            directory_entry.clone(),
            b.clone(),
        ],
        current: Some(1),
        ..PersistedState::default()
    };
    let mut queue = Queue::new();
    queue.restore_unchecked(&saved);
    let pairs: Vec<(u64, PathBuf)> = queue
        .items()
        .iter()
        .map(|item| (item.id, item.path.clone()))
        .collect();
    let missing_ids =
        tracing::subscriber::with_default(subscriber, || Queue::find_unavailable_ids(&pairs));
    queue.remove_ids(&missing_ids);

    assert_eq!(queue.len(), 2);
    assert_eq!(queue.items()[0].path, a);
    assert_eq!(queue.items()[1].path, b);
    // Current pointed at skipped index 1, so it remaps to the next surviving entry (b at index 1).
    assert_eq!(queue.current_index(), Some(1));

    let captured = warnings.lock().unwrap();
    assert_eq!(
        captured.len(),
        2,
        "expected one warning per skipped file, got: {captured:?}"
    );
    assert!(captured.iter().any(|msg| msg.contains("missing.flac")));
    assert!(captured.iter().any(|msg| msg.contains("not-a-file")));
}

#[test]
fn background_state_saver_persists_latest_snapshot_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let state_file = dir.path().join("async-state.json");
    let saver = StateSaver::background(state_file.clone());
    saver.save(PersistedState {
        volume: 0.2,
        ..PersistedState::default()
    });
    saver.save_sync(PersistedState {
        volume: 0.85,
        muted: true,
        ..PersistedState::default()
    });
    let loaded = load_state(&state_file).expect("saved state loads");
    assert!((loaded.volume - 0.85).abs() < 1e-4);
    assert!(loaded.muted);
}

#[test]
fn undo_snapshot_restores_order_and_matches_active_track_by_path() {
    let mut queue = Queue::new();
    queue.append(paths(&["a.flac", "b.flac", "c.flac"]));
    queue.select_id(queue.items()[0].id);
    queue.set_shuffle_with_seed(true, 11);
    let snapshot = queue.capture_undo();

    // Replace with [b.flac, d.flac] so b gets a fresh ID.
    let new_ids = queue.replace(paths(&["b.flac", "d.flac"]), 0);
    assert_eq!(queue.current().map(|i| i.id), Some(new_ids[0]));

    // Restoring while b.flac is playing maps active index to b.flac (index 1).
    let preserved = queue.restore_undo(snapshot.clone(), Some((new_ids[0], Path::new("b.flac"))));
    assert!(preserved);
    assert_eq!(queue.current_index(), Some(1));
    assert_shuffle_valid(&queue);

    // Restoring while d.flac is playing does not match; restores snapshot's marker (index 0).
    let preserved = queue.restore_undo(snapshot, Some((new_ids[1], Path::new("d.flac"))));
    assert!(!preserved);
    assert_eq!(queue.current_index(), Some(0));
    assert_shuffle_valid(&queue);
}

#[test]
fn shift_ids_by_matches_step_by_step_reference_across_large_deltas() {
    fn reference_shift(items: &[u64], selected: &[u64], delta: isize) -> Vec<u64> {
        let mut order = items.to_vec();
        let set: HashSet<u64> = selected.iter().copied().collect();
        let mut marks: Vec<bool> = order.iter().map(|id| set.contains(id)).collect();
        let steps = delta.unsigned_abs().min(order.len());
        for _ in 0..steps {
            let mut moved = false;
            if delta < 0 {
                for idx in 1..order.len() {
                    if marks[idx] && !marks[idx - 1] {
                        order.swap(idx, idx - 1);
                        marks.swap(idx, idx - 1);
                        moved = true;
                    }
                }
            } else {
                for idx in (0..order.len().saturating_sub(1)).rev() {
                    if marks[idx] && !marks[idx + 1] {
                        order.swap(idx, idx + 1);
                        marks.swap(idx, idx + 1);
                        moved = true;
                    }
                }
            }
            if !moved {
                break;
            }
        }
        order
    }

    let names: Vec<PathBuf> = (0..12)
        .map(|i| PathBuf::from(format!("{i:02}.flac")))
        .collect();
    for selection_pattern in [
        vec![0, 1],
        vec![1, 4, 7, 10],
        vec![3, 4, 5],
        vec![0, 5, 11],
        (0..12).collect::<Vec<_>>(),
    ] {
        for delta in [-100_isize, -5, -2, -1, 0, 1, 2, 5, 100] {
            let mut queue = Queue::new();
            let ids = queue.append(names.clone());
            queue.select_id(ids[5]);
            queue.set_shuffle_with_seed(true, 17);
            let shuffle_before = shuffled_track_ids(&queue);
            let selected: Vec<u64> = selection_pattern.iter().map(|&i| ids[i]).collect();

            let expected = reference_shift(&ids, &selected, delta);
            let changed = queue.shift_ids_by(&selected, delta);
            assert_eq!(changed, expected != ids);
            assert_eq!(queue.ids(), expected.as_slice());
            assert_eq!(queue.current().map(|item| item.id), Some(ids[5]));
            assert_shuffle_valid(&queue);
            assert_eq!(shuffled_track_ids(&queue), shuffle_before);
            for (idx, &id) in queue.ids().iter().enumerate() {
                assert_eq!(queue.index_of(id), Some(idx));
            }
        }
    }
}

#[test]
fn index_of_ids_and_revision_stay_consistent_across_mutations() {
    let mut queue = Queue::new();
    let rev0 = queue.revision();
    let ids = queue.append(paths(&["a.flac", "b.flac", "c.flac", "d.flac"]));
    assert_eq!(queue.ids(), ids.as_slice());
    assert_ne!(queue.revision(), rev0);

    // Updating metadata with new values bumps revision; repeating identical values does not.
    let rev_before_meta = queue.revision();
    assert!(queue.update_meta(
        ids[1],
        "Beta".to_owned(),
        Some("Artist".to_owned()),
        None,
        Some(Duration::from_secs(90)),
    ));
    let rev_after_meta = queue.revision();
    assert_ne!(rev_after_meta, rev_before_meta);
    assert!(!queue.update_meta(
        ids[1],
        "Beta".to_owned(),
        Some("Artist".to_owned()),
        None,
        Some(Duration::from_secs(90)),
    ));
    assert_eq!(queue.revision(), rev_after_meta);

    assert!(queue.move_item(0, 3));
    assert_eq!(queue.index_of(ids[0]), Some(3));
    assert_eq!(queue.ids(), &[ids[1], ids[2], ids[3], ids[0]]);

    assert!(!queue.remove_ids(&[ids[2]]));
    assert_eq!(queue.index_of(ids[2]), None);
    assert_eq!(queue.index_of(ids[0]), Some(2));
    assert_eq!(queue.ids(), &[ids[1], ids[3], ids[0]]);
}

#[test]
fn background_state_saver_flushes_immediately_on_sync_and_on_drop() {
    let dir = tempfile::tempdir().unwrap();
    let state_file = dir.path().join("coalesced-state.json");
    {
        let saver = StateSaver::background(state_file.clone());
        for step in 1..=20_u32 {
            saver.save(PersistedState {
                volume: (step as f32) / 20.0,
                ..PersistedState::default()
            });
        }
        let start = std::time::Instant::now();
        saver.save_sync(PersistedState {
            volume: 0.42,
            muted: true,
            ..PersistedState::default()
        });
        assert!(
            start.elapsed() < Duration::from_millis(120),
            "save_sync must flush without waiting for the debounce window"
        );
        let synced = load_state(&state_file).expect("save_sync persisted state");
        assert!((synced.volume - 0.42).abs() < 1e-4);
        assert!(synced.muted);

        // Queue a debounced write and drop immediately: Drop must flush before exit.
        saver.save(PersistedState {
            volume: 0.77,
            muted: false,
            ..PersistedState::default()
        });
    }
    let flushed_on_drop = load_state(&state_file).expect("Drop flushed pending debounced save");
    assert!((flushed_on_drop.volume - 0.77).abs() < 1e-4);
    assert!(!flushed_on_drop.muted);
}

#[test]
fn check_readable_file_reports_io_and_non_regular_errors() {
    let dir = tempfile::tempdir().unwrap();
    let track = dir.path().join("track.flac");
    fs::write(&track, b"").unwrap();
    assert!(check_readable_file(&track).is_ok());

    let missing = dir.path().join("missing.flac");
    assert!(matches!(
        check_readable_file(&missing),
        Err(TrackFileError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound
    ));

    let err = check_readable_file(dir.path()).expect_err("directory is not a regular file");
    assert!(matches!(err, TrackFileError::NotRegularFile));
    assert_eq!(err.to_string(), "not a regular file");
}

#[test]
fn load_state_rejects_non_regular_files_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    assert!(load_state(dir.path()).is_none());
    assert!(load_state(Path::new("/dev/null")).is_none());

    let fifo_path = dir.path().join("state.fifo");
    let status = Command::new("mkfifo").arg(&fifo_path).status().unwrap();
    assert!(status.success(), "mkfifo failed");

    let (tx, rx) = mpsc::channel();
    let fifo_for_thread = fifo_path.clone();
    let handle = thread::spawn(move || {
        let _ = tx.send(load_state(&fifo_for_thread));
    });

    let loaded = if let Ok(outcome) = rx.recv_timeout(Duration::from_millis(500)) {
        handle.join().unwrap();
        outcome
    } else {
        drop(OpenOptions::new().write(true).open(&fifo_path));
        let _ = handle.join();
        panic!("loading a FIFO state file blocked instead of rejecting immediately");
    };
    assert!(loaded.is_none());
}

#[test]
fn load_state_rejects_oversized_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oversized-state.json");
    let mut payload = String::with_capacity(16 * 1024 * 1024 + 64);
    payload.push('{');
    payload.push_str(&" ".repeat(16 * 1024 * 1024 + 32));
    payload.push('}');
    fs::write(&path, payload).unwrap();

    assert!(
        load_state(&path).is_none(),
        "oversized state.json must be rejected"
    );
}

#[test]
fn load_state_bounded_accepts_exact_limit_and_rejects_streaming_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("exact-state.json");
    let payload = r#"{"volume":0.5}"#;
    fs::write(&path, payload).unwrap();
    let len = fs::metadata(&path).unwrap().len();

    let exact = persistence::load_state_bounded(&path, len).expect("exact limit parses");
    assert!((exact.volume - 0.5).abs() < 1e-4);
    assert!(persistence::load_state_bounded(&path, len - 1).is_none());

    // /proc/self/stat reports st_size == 0 while streaming bytes, exercising File::take(max + 1).
    let proc_stat = Path::new("/proc/self/stat");
    if proc_stat.exists() {
        assert!(persistence::load_state_bounded(proc_stat, 8).is_none());
    }
}

#[test]
fn check_readable_file_rejects_fifo_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("pipe-track.flac");
    let status = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success(), "mkfifo failed");

    let (tx, rx) = mpsc::channel();
    let fifo_for_thread = fifo.clone();
    let handle = thread::spawn(move || {
        let _ = tx.send(check_readable_file(&fifo_for_thread));
    });
    if let Ok(result) = rx.recv_timeout(Duration::from_secs(1)) {
        handle.join().unwrap();
        assert!(matches!(result, Err(TrackFileError::NotRegularFile)));
    } else {
        drop(OpenOptions::new().write(true).open(&fifo));
        let _ = handle.join();
        panic!("check_readable_file blocked on writerless FIFO");
    }
}

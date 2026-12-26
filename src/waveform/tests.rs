use super::*;
use crate::metadata::tests::test_wav_bytes;

#[test]
fn computes_normalized_waveform_and_caches_with_stamp_invalidation() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let audio = dir.path().join("tone.wav");
    fs::write(&audio, test_wav_bytes(8_000, 8_000)).unwrap();

    assert!(load_cached(&audio, &cache).is_none());
    let computed = load_or_compute(&audio, &cache).expect("waveform computes");
    assert_eq!(computed.bins.len(), WAVEFORM_BINS);
    assert_eq!(computed.duration, Duration::from_secs(1));
    assert!(computed.bins.iter().all(|&bin| (0.0..=1.0).contains(&bin)));
    assert!(computed.bins.iter().copied().fold(0.0_f32, f32::max) > 0.9);

    let hit = load_cached(&audio, &cache).expect("cache hit after compute");
    assert_eq!(hit, computed);

    // Changing file size invalidates the cached waveform.
    fs::write(&audio, test_wav_bytes(8_000, 16_000)).unwrap();
    assert!(load_cached(&audio, &cache).is_none());
    let recomputed = load_or_compute(&audio, &cache).expect("waveform recomputes");
    assert_eq!(recomputed.duration, Duration::from_secs(2));
}

#[test]
fn invalid_audio_file_returns_error() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("corrupt.wav");
    fs::write(&bad, b"corrupt audio data").unwrap();
    assert!(compute_waveform(&bad).is_err());
}

#[test]
fn load_cached_rejects_oversized_cache_file() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let audio = dir.path().join("tone.wav");
    fs::write(&audio, test_wav_bytes(8_000, 8_000)).unwrap();

    let _ = load_or_compute(&audio, &cache).expect("waveform computes");
    let cache_file = cache_path(&cache, &audio);
    let mut raw = fs::read_to_string(&cache_file).unwrap();
    let pad = 64 * 1024 + 16 - raw.len().min(64 * 1024);
    raw.extend(std::iter::repeat_n(' ', pad));
    fs::write(&cache_file, raw).unwrap();

    assert!(
        load_cached(&audio, &cache).is_none(),
        "oversized waveform cache file must be rejected"
    );
}

#[test]
fn load_cached_rejects_fifo_without_blocking() {
    use std::{fs::OpenOptions, process::Command, sync::mpsc, thread};

    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let audio = dir.path().join("tone.wav");
    fs::write(&audio, test_wav_bytes(8_000, 8_000)).unwrap();

    let fifo_path = cache_path(&cache, &audio);
    fs::create_dir_all(fifo_path.parent().unwrap()).unwrap();
    let status = Command::new("mkfifo").arg(&fifo_path).status().unwrap();
    assert!(status.success(), "mkfifo failed");

    let (tx, rx) = mpsc::channel();
    let audio_for_thread = audio.clone();
    let cache_for_thread = cache.clone();
    let handle = thread::spawn(move || {
        let hit = load_cached(&audio_for_thread, &cache_for_thread);
        let _ = tx.send(hit);
    });

    if let Ok(hit) = rx.recv_timeout(Duration::from_millis(500)) {
        handle.join().unwrap();
        assert!(hit.is_none(), "FIFO cache path must return None");
    } else {
        drop(OpenOptions::new().write(true).open(&fifo_path));
        let _ = handle.join();
        panic!("load_cached blocked on FIFO");
    }
}

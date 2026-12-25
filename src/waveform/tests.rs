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

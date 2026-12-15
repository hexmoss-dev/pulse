//! Whole-track waveform envelope computation and on-disk caching keyed by
//! file path, modification time, and byte size.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, UNIX_EPOCH},
};

use meridian_files::{WriteOptions, write_whole};
use serde::{Deserialize, Serialize};

use crate::{
    decode::{DecodeError, DecodedAudio},
    library::stable_hash,
};

/// Number of amplitude bars across the track waveform seek bar.
pub const WAVEFORM_BINS: usize = 128;

/// Frames per intermediate envelope block (~5 ms at 48 kHz) before resampling
/// down to `WAVEFORM_BINS` so memory stays bounded even on multi-hour files.
const BLOCK_FRAMES: usize = 256;
/// Skip isolated corrupt frames while stopping hangs on malformed files.
const MAX_CONSECUTIVE_DECODE_ERRORS: usize = 64;

/// Computed waveform amplitude envelope (`0.0..=1.0` per bin) and decoded duration.
#[derive(Debug, Clone, PartialEq)]
pub struct Waveform {
    pub bins: Vec<f32>,
    pub duration: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct FileStamp {
    size: u64,
    modified_secs: u64,
    modified_nanos: u32,
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedWaveform {
    path: String,
    stamp: FileStamp,
    duration_ms: u64,
    bins: Vec<f32>,
}

/// Loads the cached waveform for `path` from `cache_dir` if its stamp matches,
/// otherwise computes it via a single decode pass unless `cancel` is set.
///
/// # Errors
/// Returns an error if the audio file cannot be opened or decoded.
pub fn load_or_compute_cancelable(
    path: &Path,
    cache_dir: &Path,
    cancel: &AtomicBool,
) -> Result<Option<Waveform>, DecodeError> {
    if cancel.load(Ordering::Acquire) {
        return Ok(None);
    }
    let stamp = read_stamp(path)?;
    let cache_file = cache_path(cache_dir, path);
    if let Some(cached) = read_cached(&cache_file, path, stamp) {
        return Ok(Some(cached));
    }
    let Some(waveform) = compute_waveform_cancelable(path, cancel)? else {
        return Ok(None);
    };
    write_cached(&cache_file, path, stamp, &waveform);
    Ok(Some(waveform))
}

/// Loads the cached waveform for `path` from `cache_dir` if its stamp matches,
/// otherwise computes it via a single decode pass and writes the cache atomically.
///
/// # Errors
/// Returns an error if the audio file cannot be opened or decoded.
#[cfg(test)]
pub fn load_or_compute(path: &Path, cache_dir: &Path) -> Result<Waveform, DecodeError> {
    let never = AtomicBool::new(false);
    load_or_compute_cancelable(path, cache_dir, &never)?.ok_or(DecodeError::NoSupportedTrack)
}

/// Reads a cached waveform only if it exists and matches `path`'s current file stamp.
#[cfg(test)]
pub fn load_cached(path: &Path, cache_dir: &Path) -> Option<Waveform> {
    let stamp = read_stamp(path).ok()?;
    let cache_file = cache_path(cache_dir, path);
    read_cached(&cache_file, path, stamp)
}

/// Decodes `path` once and computes `WAVEFORM_BINS` normalized amplitude bars.
///
/// # Errors
/// Returns an error if opening or decoding fails.
#[cfg(test)]
pub fn compute_waveform(path: &Path) -> Result<Waveform, DecodeError> {
    let never = AtomicBool::new(false);
    compute_waveform_cancelable(path, &never)?.ok_or(DecodeError::NoSupportedTrack)
}

fn compute_waveform_cancelable(
    path: &Path,
    cancel: &AtomicBool,
) -> Result<Option<Waveform>, DecodeError> {
    let mut audio = DecodedAudio::open(path)?;
    let sample_rate = audio.sample_rate().max(1);
    let container_duration = audio.duration();

    let mut pcm = Vec::with_capacity(8192);
    let est_blocks = container_duration.map_or(0, |dur| {
        ((dur.as_secs_f64() * f64::from(sample_rate)) as usize / BLOCK_FRAMES).min(262_144)
    });
    let mut blocks = Vec::with_capacity(est_blocks);
    let mut accum = BlockAccum::default();
    let mut consecutive_errors = 0_usize;

    loop {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        pcm.clear();
        match audio.decode_next(&mut pcm) {
            Ok(Some(_)) => {
                consecutive_errors = 0;
            }
            Ok(None) => break,
            Err(DecodeError::Media(meridian_media::audio::AudioError::Symphonia(
                symphonia::core::errors::Error::DecodeError(msg),
            ))) => {
                consecutive_errors += 1;
                if consecutive_errors >= MAX_CONSECUTIVE_DECODE_ERRORS {
                    return Err(DecodeError::Container(
                        symphonia::core::errors::Error::DecodeError(msg),
                    ));
                }
                continue;
            }
            Err(err) => return Err(err),
        }
        let channels = audio.channels().max(1);
        accum.absorb_interleaved(&pcm, channels, &mut blocks);
    }
    accum.flush(&mut blocks);

    let decoded_duration =
        Duration::from_secs_f64(accum.total_frames as f64 / f64::from(sample_rate));
    let duration = container_duration
        .filter(|dur| !dur.is_zero())
        .unwrap_or(decoded_duration);
    let bins = resample_and_normalize(&blocks, WAVEFORM_BINS);
    Ok(Some(Waveform { bins, duration }))
}

#[derive(Default)]
struct BlockAccum {
    total_frames: u64,
    sum_sq: f32,
    peak: f32,
    frames: usize,
}

impl BlockAccum {
    fn absorb_interleaved(&mut self, pcm: &[f32], channels: usize, blocks: &mut Vec<f32>) {
        match channels {
            1 => {
                for &sample in pcm {
                    self.push_mono(sample, blocks);
                }
            }
            2 => {
                for frame in pcm.chunks_exact(2) {
                    self.push_mono((frame[0] + frame[1]) * 0.5, blocks);
                }
            }
            _ => {
                let inv = 1.0 / channels as f32;
                for frame in pcm.chunks_exact(channels) {
                    let mono = frame.iter().copied().sum::<f32>() * inv;
                    self.push_mono(mono, blocks);
                }
            }
        }
    }

    #[inline]
    fn push_mono(&mut self, mono: f32, blocks: &mut Vec<f32>) {
        let abs = mono.abs();
        self.sum_sq += mono * mono;
        self.peak = self.peak.max(abs);
        self.frames += 1;
        self.total_frames += 1;
        if self.frames >= BLOCK_FRAMES {
            blocks.push(block_level(self.sum_sq, self.peak, self.frames));
            self.sum_sq = 0.0;
            self.peak = 0.0;
            self.frames = 0;
        }
    }

    fn flush(&mut self, blocks: &mut Vec<f32>) {
        if self.frames > 0 {
            blocks.push(block_level(self.sum_sq, self.peak, self.frames));
            self.sum_sq = 0.0;
            self.peak = 0.0;
            self.frames = 0;
        }
    }
}

fn block_level(sum_sq: f32, peak: f32, frames: usize) -> f32 {
    let rms = (sum_sq / frames.max(1) as f32).sqrt();
    // Blend RMS and peak so transients stay visible without hiding loud sections.
    (rms * 0.7 + peak * 0.3).clamp(0.0, 1.0)
}

fn resample_and_normalize(blocks: &[f32], target: usize) -> Vec<f32> {
    if target == 0 {
        return Vec::new();
    }
    if blocks.is_empty() {
        return vec![0.0; target];
    }
    let mut bins = Vec::with_capacity(target);
    let len = blocks.len();
    for idx in 0..target {
        let start = (idx * len) / target;
        let end = (((idx + 1) * len) / target).max(start + 1).min(len);
        let value = blocks[start..end].iter().copied().fold(0.0_f32, f32::max);
        bins.push(value);
    }
    let peak = bins.iter().copied().fold(0.0_f32, f32::max);
    if peak > 1e-5 {
        for value in &mut bins {
            // Mild perceptual lift so quieter passages remain legible.
            *value = (*value / peak).powf(0.75).clamp(0.0, 1.0);
        }
    }
    bins
}

fn read_stamp(path: &Path) -> Result<FileStamp, DecodeError> {
    let meta = fs::metadata(path)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or((0, 0), |dur| (dur.as_secs(), dur.subsec_nanos()));
    Ok(FileStamp {
        size: meta.len(),
        modified_secs: modified.0,
        modified_nanos: modified.1,
    })
}

fn cache_path(cache_dir: &Path, path: &Path) -> PathBuf {
    let key = stable_hash(path.as_os_str().as_encoded_bytes());
    cache_dir.join("waveforms").join(format!("{key:016x}.json"))
}

fn read_cached(cache_file: &Path, path: &Path, stamp: FileStamp) -> Option<Waveform> {
    let text = fs::read_to_string(cache_file).ok()?;
    let cached: CachedWaveform = serde_json::from_str(&text).ok()?;
    if cached.path != path.to_string_lossy()
        || cached.stamp != stamp
        || cached.bins.len() != WAVEFORM_BINS
    {
        return None;
    }
    Some(Waveform {
        bins: cached.bins,
        duration: Duration::from_millis(cached.duration_ms),
    })
}

fn write_cached(cache_file: &Path, path: &Path, stamp: FileStamp, waveform: &Waveform) {
    let payload = CachedWaveform {
        path: path.to_string_lossy().into_owned(),
        stamp,
        duration_ms: u64::try_from(waveform.duration.as_millis()).unwrap_or(u64::MAX),
        bins: waveform.bins.clone(),
    };
    let Ok(bytes) = serde_json::to_vec(&payload) else {
        return;
    };
    if let Err(error) = write_whole(cache_file, &bytes, WriteOptions::DEFAULT) {
        tracing::debug!("cannot cache waveform at {}: {error}", cache_file.display());
    }
}

#[cfg(test)]
mod tests {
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
}

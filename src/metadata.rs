//! Track metadata (title, artist, album, duration) and embedded cover art read
//! via Symphonia, with clean filename fallbacks and on-disk cover caching for MPRIS.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use meridian_files::{WriteOptions, write_whole};
use symphonia::core::{
    codecs::CODEC_TYPE_NULL,
    formats::FormatOptions,
    io::{MediaSourceStream, MediaSourceStreamOptions},
    meta::{Limit, MetadataOptions, MetadataRevision, StandardTagKey, StandardVisualKey, Visual},
    probe::Hint,
    units::TimeBase,
};

use crate::library::{fallback_title, stable_hash};

/// Cap embedded cover art at 8 MiB to bound memory usage on malformed tags.
const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;
const MAX_METADATA_BYTES: usize = 4 * 1024 * 1024;

/// Embedded cover art bytes and MIME type.
#[derive(Debug, Clone)]
pub struct CoverArt {
    pub bytes: Arc<[u8]>,
    pub mime: String,
    pub cached_path: Option<PathBuf>,
}

/// Tag metadata extracted from an audio file.
#[derive(Debug, Clone)]
pub struct TrackMeta {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: Option<Duration>,
    pub cover: Option<CoverArt>,
}

impl TrackMeta {
    /// Fallback metadata derived solely from the filename.
    pub fn fallback(path: &Path) -> Self {
        Self {
            title: fallback_title(path),
            artist: None,
            album: None,
            duration: None,
            cover: None,
        }
    }
}

/// Reads tags, duration, and embedded cover art from `path`.
/// Falls back cleanly to filename-derived title when tags are absent or unreadable.
pub fn read_track_meta(path: &Path, cache_dir: Option<&Path>) -> TrackMeta {
    match probe_track_meta(path, cache_dir) {
        Some(meta) => meta,
        None => TrackMeta::fallback(path),
    }
}

fn probe_track_meta(path: &Path, cache_dir: Option<&Path>) -> Option<TrackMeta> {
    let file = File::open(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(ext);
    }
    let meta_opts = MetadataOptions {
        limit_metadata_bytes: Limit::Maximum(MAX_METADATA_BYTES),
        limit_visual_bytes: Limit::Maximum(MAX_COVER_BYTES),
    };
    let mut probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &meta_opts)
        .ok()?;
    let duration = probe_track_duration(probed.format.tracks());

    let mut extracted = ExtractedTags::default();
    if let Some(mut container_meta) = probed.metadata.get()
        && let Some(revision) = container_meta.skip_to_latest()
    {
        extracted.absorb(revision);
    }
    if let Some(revision) = probed.format.metadata().skip_to_latest() {
        extracted.absorb(revision);
    }
    Some(extracted.into_track_meta(path, duration, cache_dir))
}

fn probe_track_duration(tracks: &[symphonia::core::formats::Track]) -> Option<Duration> {
    tracks
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .and_then(|track| {
            let params = &track.codec_params;
            let time_base = params
                .time_base
                .or_else(|| params.sample_rate.map(|rate| TimeBase::new(1, rate)))?;
            let time = time_base.calc_time(params.n_frames?);
            Some(
                Duration::from_secs(time.seconds)
                    .saturating_add(Duration::from_secs_f64(time.frac)),
            )
        })
}

#[derive(Default)]
struct ExtractedTags {
    title: Option<String>,
    artist: Option<String>,
    album_artist: Option<String>,
    album: Option<String>,
    cover: Option<(Vec<u8>, String)>,
    cover_is_front: bool,
}

impl ExtractedTags {
    fn absorb(&mut self, revision: &MetadataRevision) {
        for tag in revision.tags() {
            let value = tag.value.to_string();
            let trimmed = value.trim();
            if trimmed.is_empty() {
                continue;
            }
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) if self.title.is_none() => {
                    self.title = Some(trimmed.to_owned());
                }
                Some(StandardTagKey::Artist) if self.artist.is_none() => {
                    self.artist = Some(trimmed.to_owned());
                }
                Some(StandardTagKey::AlbumArtist) if self.album_artist.is_none() => {
                    self.album_artist = Some(trimmed.to_owned());
                }
                Some(StandardTagKey::Album) if self.album.is_none() => {
                    self.album = Some(trimmed.to_owned());
                }
                _ => {}
            }
        }
        for visual in revision.visuals() {
            self.absorb_visual(visual);
        }
    }

    fn absorb_visual(&mut self, visual: &Visual) {
        if visual.data.is_empty() || visual.data.len() > MAX_COVER_BYTES {
            return;
        }
        let is_front = visual.usage == Some(StandardVisualKey::FrontCover);
        if self.cover.is_none() || (is_front && !self.cover_is_front) {
            self.cover = Some((visual.data.to_vec(), visual.media_type.clone()));
            self.cover_is_front = is_front;
        }
    }

    fn into_track_meta(
        self,
        path: &Path,
        duration: Option<Duration>,
        cache_dir: Option<&Path>,
    ) -> TrackMeta {
        let title = self
            .title
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| fallback_title(path));
        let artist = self
            .artist
            .or(self.album_artist)
            .filter(|text| !text.trim().is_empty());
        let album = self.album.filter(|text| !text.trim().is_empty());
        let cover = self.cover.map(|(bytes, mime)| {
            let cached_path = cache_dir.and_then(|dir| write_cover_cache(dir, path, &mime, &bytes));
            CoverArt {
                bytes: Arc::from(bytes),
                mime,
                cached_path,
            }
        });
        TrackMeta {
            title,
            artist,
            album,
            duration,
            cover,
        }
    }
}

fn write_cover_cache(cache_dir: &Path, path: &Path, mime: &str, bytes: &[u8]) -> Option<PathBuf> {
    let stamp = file_stamp_key(path);
    let key = stable_hash(format!("{}:{stamp}", path.display()).as_bytes());
    let ext = cover_extension(mime);
    let dest = cache_dir.join("covers").join(format!("{key:016x}.{ext}"));
    if dest.exists() {
        return Some(dest);
    }
    if let Err(error) = write_whole(&dest, bytes, WriteOptions::DEFAULT) {
        tracing::debug!("cannot cache cover art at {}: {error}", dest.display());
        return None;
    }
    Some(dest)
}

fn file_stamp_key(path: &Path) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return String::new();
    };
    let size = meta.len();
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or((0, 0), |dur| (dur.as_secs(), dur.subsec_nanos()));
    format!("{size}:{}:{}", modified.0, modified.1)
}

fn cover_extension(mime: &str) -> &'static str {
    let lower = mime.to_ascii_lowercase();
    if lower.contains("png") {
        "png"
    } else if lower.contains("webp") {
        "webp"
    } else {
        "jpg"
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn missing_or_untagged_file_falls_back_to_filename_stem() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("03 - Midnight Drive.wav");
        fs::write(&path, b"not a valid wav").unwrap();

        let meta = read_track_meta(&path, Some(dir.path()));
        assert_eq!(meta.title, "03 - Midnight Drive");
        assert_eq!(meta.artist, None);
        assert_eq!(meta.album, None);
        assert!(meta.cover.is_none());
    }

    #[test]
    fn valid_wav_reads_duration_and_falls_back_title() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tone.wav");
        let wav = test_wav_bytes(8_000, 8_000);
        fs::write(&path, wav).unwrap();

        let meta = read_track_meta(&path, Some(dir.path()));
        assert_eq!(meta.title, "Tone");
        assert_eq!(meta.duration, Some(Duration::from_secs(1)));
        assert!(meta.cover.is_none());
    }

    pub(crate) fn test_wav_bytes(sample_rate: u32, frames: usize) -> Vec<u8> {
        let samples: Vec<i16> = (0..frames)
            .map(|idx| {
                let phase = (idx as f32 * 440.0 * std::f32::consts::TAU) / sample_rate as f32;
                (phase.sin() * 16_000.0) as i16
            })
            .collect();
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&1_u16.to_le_bytes());
        fmt.extend_from_slice(&1_u16.to_le_bytes());
        fmt.extend_from_slice(&sample_rate.to_le_bytes());
        fmt.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        fmt.extend_from_slice(&2_u16.to_le_bytes());
        fmt.extend_from_slice(&16_u16.to_le_bytes());
        let chunk = |id: &[u8; 4], body: &[u8]| {
            [
                id.as_slice(),
                &u32::try_from(body.len()).unwrap().to_le_bytes(),
                body,
            ]
            .concat()
        };
        let body = [&b"WAVE"[..], &chunk(b"fmt ", &fmt), &chunk(b"data", &data)].concat();
        chunk(b"RIFF", &body)
    }
}

//! Track metadata (title, artist, album, duration) and embedded cover art read
//! via Symphonia, with clean filename fallbacks and on-disk cover caching for MPRIS.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use meridian_files::{WriteOptions, write_whole};
use symphonia::core::{
    codecs::{CodecParameters, audio::CODEC_ID_NULL_AUDIO},
    common::Limit,
    formats::{FormatOptions, Track, probe::Hint},
    io::{MediaSourceStream, MediaSourceStreamOptions},
    meta::{Metadata, MetadataOptions, MetadataRevision, StandardTag, StandardVisualKey, Visual},
    units::TimeBase,
};

use crate::library::{fallback_title, stable_hash};

/// Cap embedded cover art at 8 MiB to bound memory usage on malformed tags.
const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;
const MAX_METADATA_BYTES: usize = 4 * 1024 * 1024;
/// Bounds worker-local cover dedup entries during large album imports.
pub const MAX_BATCH_COVER_DEDUP: usize = 32;

/// Worker-local map reusing cover bytes and cached paths across tracks in an album.
pub type CoverDedupCache = HashMap<u64, (Arc<[u8]>, Option<PathBuf>)>;

/// Embedded cover art bytes and MIME type.
#[derive(Debug, Clone)]
pub struct CoverArt {
    pub bytes: Arc<[u8]>,
    pub content_hash: u64,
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
#[cfg(test)]
pub fn read_track_meta(path: &Path, cache_dir: Option<&Path>) -> TrackMeta {
    match probe_track_meta(path, cache_dir, None) {
        Some(meta) => meta,
        None => TrackMeta::fallback(path),
    }
}

/// Reads track metadata while deduplicating identical embedded cover art
/// against `seen` so album batches share one `Arc<[u8]>` and skip repeated
/// cover-cache filesystem checks.
pub fn read_track_meta_dedup(
    path: &Path,
    cache_dir: Option<&Path>,
    seen: &mut CoverDedupCache,
) -> TrackMeta {
    match probe_track_meta(path, cache_dir, Some(seen)) {
        Some(meta) => meta,
        None => TrackMeta::fallback(path),
    }
}

fn probe_track_meta(
    path: &Path,
    cache_dir: Option<&Path>,
    seen: Option<&mut CoverDedupCache>,
) -> Option<TrackMeta> {
    let file = crate::library::open_regular_file(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(ext);
    }
    let meta_opts = MetadataOptions::default()
        .limit_tag_bytes(Limit::Maximum(MAX_METADATA_BYTES))
        .limit_visual_bytes(Limit::Maximum(MAX_COVER_BYTES));
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), meta_opts)
        .ok()?;
    let duration = probe_track_duration(format.tracks());

    let mut extracted = ExtractedTags::default();
    extracted.absorb_log(format.metadata());
    Some(extracted.into_track_meta(path, duration, cache_dir, seen))
}

fn probe_track_duration(tracks: &[Track]) -> Option<Duration> {
    tracks.iter().find_map(|track| {
        let Some(CodecParameters::Audio(params)) = track.codec_params.as_ref() else {
            return None;
        };
        if params.codec == CODEC_ID_NULL_AUDIO {
            return None;
        }
        let time_base = track
            .time_base
            .or_else(|| params.sample_rate.and_then(TimeBase::try_from_recip))?;
        let duration = crate::decode::duration_to_std(time_base, track.duration?)?;
        (!duration.is_zero()).then_some(duration)
    })
}

#[derive(Default)]
struct ExtractedTags {
    title: Option<String>,
    artist: Option<String>,
    album_artist: Option<String>,
    album: Option<String>,
    cover: Option<(Arc<[u8]>, String)>,
    cover_is_front: bool,
}

impl ExtractedTags {
    fn absorb_log(&mut self, mut metadata: Metadata<'_>) {
        let mut earlier = Vec::new();
        while let Some(revision) = metadata.pop() {
            earlier.push(revision);
        }
        if let Some(latest) = metadata.current() {
            self.absorb(latest);
        }
        for revision in earlier.iter().rev() {
            self.absorb(revision);
        }
    }

    fn absorb(&mut self, revision: &MetadataRevision) {
        for tag in &revision.media.tags {
            match tag.std.as_ref() {
                Some(StandardTag::TrackTitle(value)) if self.title.is_none() => {
                    let trimmed = value.trim();
                    if !trimmed.is_empty() {
                        self.title = Some(trimmed.to_owned());
                    }
                }
                Some(StandardTag::Artist(value)) if self.artist.is_none() => {
                    let trimmed = value.trim();
                    if !trimmed.is_empty() {
                        self.artist = Some(trimmed.to_owned());
                    }
                }
                Some(StandardTag::AlbumArtist(value)) if self.album_artist.is_none() => {
                    let trimmed = value.trim();
                    if !trimmed.is_empty() {
                        self.album_artist = Some(trimmed.to_owned());
                    }
                }
                Some(StandardTag::Album(value)) if self.album.is_none() => {
                    let trimmed = value.trim();
                    if !trimmed.is_empty() {
                        self.album = Some(trimmed.to_owned());
                    }
                }
                _ => {}
            }
        }
        for visual in &revision.media.visuals {
            self.absorb_visual(visual);
        }
    }

    fn absorb_visual(&mut self, visual: &Visual) {
        if visual.data.is_empty() || visual.data.len() > MAX_COVER_BYTES {
            return;
        }
        let is_front = visual.usage == Some(StandardVisualKey::FrontCover);
        if self.cover.is_none() || (is_front && !self.cover_is_front) {
            self.cover = Some((
                Arc::from(visual.data.as_ref()),
                visual.media_type.clone().unwrap_or_default(),
            ));
            self.cover_is_front = is_front;
        }
    }

    fn into_track_meta(
        self,
        path: &Path,
        duration: Option<Duration>,
        cache_dir: Option<&Path>,
        seen: Option<&mut CoverDedupCache>,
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
            let content_hash = stable_hash(&bytes);
            if let Some(cache) = seen {
                if let Some((shared_bytes, cached_path)) = cache.get(&content_hash) {
                    return CoverArt {
                        bytes: Arc::clone(shared_bytes),
                        content_hash,
                        cached_path: cached_path.clone(),
                    };
                }
                let cached_path =
                    cache_dir.and_then(|dir| write_cover_cache(dir, content_hash, &mime, &bytes));
                if cache.len() >= MAX_BATCH_COVER_DEDUP {
                    cache.clear();
                }
                cache.insert(content_hash, (Arc::clone(&bytes), cached_path.clone()));
                return CoverArt {
                    bytes,
                    content_hash,
                    cached_path,
                };
            }
            let cached_path =
                cache_dir.and_then(|dir| write_cover_cache(dir, content_hash, &mime, &bytes));
            CoverArt {
                bytes,
                content_hash,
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

fn write_cover_cache(
    cache_dir: &Path,
    content_hash: u64,
    mime: &str,
    bytes: &[u8],
) -> Option<PathBuf> {
    let ext = cover_extension(mime);
    let dest = cache_dir
        .join("covers")
        .join(format!("{content_hash:016x}.{ext}"));
    if dest.exists() {
        return Some(dest);
    }
    if let Err(error) = write_whole(&dest, bytes, WriteOptions::DEFAULT) {
        tracing::debug!("cannot cache cover art at {}: {error}", dest.display());
        return None;
    }
    Some(dest)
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
pub(crate) mod tests;

//! Audio file decoding via `meridian-media`: `AudioFile` for Symphonia codecs
//! and `AudioDecoder` with Symphonia demuxing for Ogg/Matroska Opus tracks.

use std::{io, path::Path, time::Duration};

use meridian_media::{
    audio::{AudioDecoder, AudioError, symphonia::AudioFile},
    mp4::{AudioCodec, AudioTrack},
};
use symphonia::core::{
    codecs::{CodecParameters, audio::well_known::CODEC_ID_OPUS},
    errors::Error as SymphoniaError,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo, Track, probe::Hint},
    io::{MediaSourceStream, MediaSourceStreamOptions},
    meta::MetadataOptions,
    units::{Duration as SymphoniaDuration, Time, TimeBase, Timestamp},
};

const OPUS_RATE: u32 = 48_000;

/// Errors returned while opening, seeking, or decoding an audio file.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("cannot open audio file: {0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Media(#[from] AudioError),
    #[error("audio container error: {0}")]
    Container(#[from] SymphoniaError),
    #[error("file contains no supported audio track")]
    NoSupportedTrack,
}

/// Decoded audio stream abstraction supporting Symphonia codecs and Opus.
pub struct DecodedAudio(DecoderBackend);

enum DecoderBackend {
    Symphonia(Box<AudioFile>),
    Opus(Box<OpusStream>),
}

struct OpusStream {
    format: Box<dyn FormatReader>,
    decoder: AudioDecoder,
    track_id: u32,
    time_base: TimeBase,
    duration: Option<Duration>,
    seek_target: Option<Duration>,
}

impl DecodedAudio {
    /// Opens `path` for decoding, preferring `meridian-media`'s `AudioFile` and
    /// falling back to `libopus` when the container carries an Opus track.
    ///
    /// # Errors
    /// Returns an error if the file cannot be read or contains no decodable track.
    pub fn open(path: &Path) -> Result<Self, DecodeError> {
        let extension = path.extension().and_then(|ext| ext.to_str());
        let file = crate::library::open_regular_file(path)?;
        match AudioFile::open(file, extension) {
            Ok(audio) => Ok(Self(DecoderBackend::Symphonia(Box::new(audio)))),
            Err(primary_error) => match open_opus_stream(path, extension) {
                Ok(opus) => Ok(Self(DecoderBackend::Opus(Box::new(opus)))),
                Err(DecodeError::NoSupportedTrack | DecodeError::Container(_)) => {
                    Err(DecodeError::Media(primary_error))
                }
                Err(opus_error) => Err(opus_error),
            },
        }
    }

    pub fn sample_rate(&self) -> u32 {
        match &self.0 {
            DecoderBackend::Symphonia(audio) => audio.sample_rate().max(8_000),
            DecoderBackend::Opus(opus) => opus.decoder.sample_rate(),
        }
    }

    pub fn channels(&self) -> usize {
        match &self.0 {
            DecoderBackend::Symphonia(audio) => audio.channels().clamp(1, 2),
            DecoderBackend::Opus(opus) => opus.decoder.channels().clamp(1, 2),
        }
    }

    pub fn duration(&self) -> Option<Duration> {
        match &self.0 {
            DecoderBackend::Symphonia(audio) => audio.duration(),
            DecoderBackend::Opus(opus) => opus.duration,
        }
    }

    /// Seeks the audio stream to `position`, returning the actual position reached.
    ///
    /// # Errors
    /// Returns an error if seeking fails.
    pub fn seek(&mut self, position: Duration) -> Result<Duration, DecodeError> {
        match &mut self.0 {
            DecoderBackend::Symphonia(audio) => Ok(audio.seek(position)?),
            DecoderBackend::Opus(opus) => opus.seek(position),
        }
    }

    /// Decodes the next packet, appending interleaved `f32` PCM to `out`.
    /// Returns `Ok(None)` at end of stream.
    ///
    /// # Errors
    /// Returns an error on unrecoverable I/O or decode failures.
    pub fn decode_next(&mut self, out: &mut Vec<f32>) -> Result<Option<Duration>, DecodeError> {
        match &mut self.0 {
            DecoderBackend::Symphonia(audio) => Ok(audio.decode_next(out)?),
            DecoderBackend::Opus(opus) => opus.decode_next(out),
        }
    }
}

fn open_opus_stream(path: &Path, extension: Option<&str>) -> Result<OpusStream, DecodeError> {
    let file = crate::library::open_regular_file(path)?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(ext) = extension {
        hint.with_extension(ext);
    }
    let format = symphonia::default::get_probe().probe(
        &hint,
        mss,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?;
    let (track_id, channels, pre_skip, time_base, duration) = extract_opus_track(format.tracks())?;
    let audio_track = AudioTrack {
        codec: AudioCodec::Opus,
        sample_rate: OPUS_RATE,
        channels,
        pre_skip,
        timescale: OPUS_RATE,
        samples: Vec::new(),
        language: None,
        title: None,
    };
    let decoder = AudioDecoder::open(&audio_track)?;
    Ok(OpusStream {
        format,
        decoder,
        track_id,
        time_base,
        duration,
        seek_target: None,
    })
}

fn extract_opus_track(
    tracks: &[Track],
) -> Result<(u32, u8, u16, TimeBase, Option<Duration>), DecodeError> {
    let (track, params) = tracks
        .iter()
        .find_map(|track| match track.codec_params.as_ref() {
            Some(CodecParameters::Audio(params)) if params.codec == CODEC_ID_OPUS => {
                Some((track, params))
            }
            _ => None,
        })
        .ok_or(DecodeError::NoSupportedTrack)?;
    let channels = params
        .channels
        .as_ref()
        .map_or(2_u8, |ch| u8::try_from(ch.count().clamp(1, 2)).unwrap_or(2));
    let pre_skip = u16::try_from(track.delay.unwrap_or(0)).unwrap_or(0);
    let time_base = track
        .time_base
        .unwrap_or_else(|| TimeBase::try_from_recip(OPUS_RATE).expect("OPUS_RATE is non-zero"));
    let duration = track
        .duration
        .and_then(|dur| duration_to_std(time_base, dur));
    Ok((track.id, channels, pre_skip, time_base, duration))
}

impl OpusStream {
    fn seek(&mut self, position: Duration) -> Result<Duration, DecodeError> {
        let seconds = i64::try_from(position.as_secs()).unwrap_or(i64::MAX);
        let time = Time::try_new(seconds, position.subsec_nanos()).unwrap_or(Time::MAX);
        let seeked = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time,
                track_id: Some(self.track_id),
            },
        )?;
        self.decoder.reset();
        let target = time_to_duration(self.time_base, seeked.required_ts);
        self.seek_target = Some(target);
        Ok(target)
    }

    fn decode_next(&mut self, out: &mut Vec<f32>) -> Result<Option<Duration>, DecodeError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    self.seek_target = None;
                    return Ok(None);
                }
                Err(SymphoniaError::IoError(err)) if err.kind() == io::ErrorKind::UnexpectedEof => {
                    self.seek_target = None;
                    return Ok(None);
                }
                Err(err) => return Err(DecodeError::Container(err)),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let start = out.len();
            self.decoder.decode(&packet.data, out)?;
            if out.len() == start {
                continue;
            }
            let pts = time_to_duration(self.time_base, packet.pts);
            if let Some(kept) = self.trim_to_seek_target(pts, start, out) {
                return Ok(Some(kept));
            }
        }
    }

    fn trim_to_seek_target(
        &mut self,
        pts: Duration,
        start: usize,
        out: &mut Vec<f32>,
    ) -> Option<Duration> {
        let Some(target) = self.seek_target.take() else {
            return Some(pts);
        };
        let early = target.saturating_sub(pts);
        let rate = f64::from(self.decoder.sample_rate());
        let channels = self.decoder.channels().clamp(1, 2);
        let frames = (early.as_secs_f64() * rate).round() as usize;
        let samples = frames.saturating_mul(channels);
        if samples >= out.len() - start {
            out.truncate(start);
            self.seek_target = Some(target);
            return None;
        }
        out.drain(start..start + samples);
        Some(pts.max(target))
    }
}

pub(crate) fn duration_to_std(time_base: TimeBase, dur: SymphoniaDuration) -> Option<Duration> {
    time_base.calc_duration(dur).map(symphonia_time_to_duration)
}

pub(crate) fn time_to_duration(time_base: TimeBase, ts: Timestamp) -> Duration {
    symphonia_time_to_duration(time_base.calc_time_saturating(ts))
}

fn symphonia_time_to_duration(time: Time) -> Duration {
    if time <= Time::ZERO {
        return Duration::ZERO;
    }
    let (seconds, nanos) = time.parts();
    Duration::new(seconds as u64, nanos)
}

#[cfg(test)]
mod tests;

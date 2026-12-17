//! Audio file decoding via `meridian-media`: `AudioFile` for Symphonia codecs
//! and `AudioDecoder` with Symphonia demuxing for Ogg/Matroska Opus tracks.

use std::{fs::File, io, path::Path, time::Duration};

use meridian_media::{
    audio::{AudioDecoder, AudioError, symphonia::AudioFile},
    mp4::{AudioCodec, AudioTrack},
};
use symphonia::core::{
    codecs::CODEC_TYPE_OPUS,
    errors::Error as SymphoniaError,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
    io::{MediaSourceStream, MediaSourceStreamOptions},
    meta::MetadataOptions,
    probe::Hint,
    units::{Time, TimeBase},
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
        let file = File::open(path)?;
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
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(ext) = extension {
        hint.with_extension(ext);
    }
    let options = FormatOptions {
        enable_gapless: true,
        ..FormatOptions::default()
    };
    let probed = symphonia::default::get_probe().format(
        &hint,
        mss,
        &options,
        &MetadataOptions::default(),
    )?;
    let (track_id, channels, pre_skip, time_base, duration) =
        extract_opus_track(probed.format.tracks())?;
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
        format: probed.format,
        decoder,
        track_id,
        time_base,
        duration,
        seek_target: None,
    })
}

fn extract_opus_track(
    tracks: &[symphonia::core::formats::Track],
) -> Result<(u32, u8, u16, TimeBase, Option<Duration>), DecodeError> {
    let track = tracks
        .iter()
        .find(|track| track.codec_params.codec == CODEC_TYPE_OPUS)
        .ok_or(DecodeError::NoSupportedTrack)?;
    let params = &track.codec_params;
    let channels = params
        .channels
        .map_or(2_u8, |ch| u8::try_from(ch.count().clamp(1, 2)).unwrap_or(2));
    let pre_skip = u16::try_from(params.delay.unwrap_or(0)).unwrap_or(0);
    let time_base = params
        .time_base
        .unwrap_or_else(|| TimeBase::new(1, OPUS_RATE));
    let duration = params
        .n_frames
        .map(|frames| time_to_duration(time_base, frames));
    Ok((track.id, channels, pre_skip, time_base, duration))
}

impl OpusStream {
    fn seek(&mut self, position: Duration) -> Result<Duration, DecodeError> {
        let time = Time::new(position.as_secs(), f64::from(position.subsec_nanos()) / 1e9);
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
                Ok(packet) => packet,
                Err(SymphoniaError::IoError(err)) if err.kind() == io::ErrorKind::UnexpectedEof => {
                    self.seek_target = None;
                    return Ok(None);
                }
                Err(err) => return Err(DecodeError::Container(err)),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let start = out.len();
            self.decoder.decode(packet.buf(), out)?;
            if out.len() == start {
                continue;
            }
            let pts = time_to_duration(self.time_base, packet.ts());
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

pub(crate) fn time_to_duration(time_base: TimeBase, ts: u64) -> Duration {
    if time_base.denom == 0 {
        return Duration::ZERO;
    }
    symphonia_time_to_duration(time_base.calc_time(ts))
}

fn symphonia_time_to_duration(time: Time) -> Duration {
    let frac = if time.frac.is_finite() && time.frac >= 0.0 {
        Duration::from_secs_f64(time.frac.min(1.0))
    } else {
        Duration::ZERO
    };
    Duration::from_secs(time.seconds).saturating_add(frac)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use symphonia::core::{
        formats::{Cue, Packet, SeekedTo, Track},
        meta::{Metadata, MetadataLog},
    };

    use super::*;

    /// RFC 6716 20 ms fullband mono Opus silence frame (960 samples at 48 kHz).
    const OPUS_SILENT_20MS: [u8; 3] = [0xf8, 0xff, 0xfe];

    struct StubReader {
        packets: VecDeque<Packet>,
        tracks: Vec<Track>,
        cues: Vec<Cue>,
        metadata: MetadataLog,
    }

    impl StubReader {
        fn new(packets: Vec<Packet>) -> Self {
            Self {
                packets: packets.into(),
                tracks: Vec::new(),
                cues: Vec::new(),
                metadata: MetadataLog::default(),
            }
        }
    }

    impl FormatReader for StubReader {
        fn try_new(
            _source: MediaSourceStream,
            _options: &FormatOptions,
        ) -> symphonia::core::errors::Result<Self> {
            Err(SymphoniaError::Unsupported("stub reader"))
        }

        fn cues(&self) -> &[Cue] {
            &self.cues
        }

        fn metadata(&mut self) -> Metadata<'_> {
            self.metadata.metadata()
        }

        fn seek(
            &mut self,
            _mode: SeekMode,
            _to: SeekTo,
        ) -> symphonia::core::errors::Result<SeekedTo> {
            Err(SymphoniaError::Unsupported("stub reader"))
        }

        fn tracks(&self) -> &[Track] {
            &self.tracks
        }

        fn next_packet(&mut self) -> symphonia::core::errors::Result<Packet> {
            self.packets.pop_front().ok_or_else(|| {
                SymphoniaError::IoError(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"))
            })
        }

        fn into_inner(self: Box<Self>) -> MediaSourceStream {
            unreachable!("stub reader has no media source")
        }
    }

    fn opus_stream(
        packets: Vec<Packet>,
        pre_skip: u16,
        seek_target: Option<Duration>,
    ) -> OpusStream {
        let track = AudioTrack {
            codec: AudioCodec::Opus,
            sample_rate: OPUS_RATE,
            channels: 1,
            pre_skip,
            timescale: OPUS_RATE,
            samples: Vec::new(),
            language: None,
            title: None,
        };
        OpusStream {
            format: Box::new(StubReader::new(packets)),
            decoder: AudioDecoder::open(&track).expect("opus decoder opens"),
            track_id: 1,
            time_base: TimeBase::new(1, OPUS_RATE),
            duration: None,
            seek_target,
        }
    }

    #[test]
    fn time_to_duration_guards_invalid_timebase_and_non_finite_fraction() {
        assert_eq!(
            time_to_duration(TimeBase { numer: 1, denom: 0 }, 48_000),
            Duration::ZERO
        );
        assert_eq!(
            symphonia_time_to_duration(Time::new(3, f64::NAN)),
            Duration::from_secs(3)
        );
        assert_eq!(
            symphonia_time_to_duration(Time::new(3, -0.5)),
            Duration::from_secs(3)
        );
        assert_eq!(
            time_to_duration(TimeBase::new(1, 48_000), 72_000),
            Duration::from_millis(1500)
        );
    }

    #[test]
    fn opus_decode_next_skips_pre_target_packets_in_one_call() {
        let packets = vec![
            Packet::new_from_slice(1, 0, 960, &OPUS_SILENT_20MS),
            Packet::new_from_slice(1, 960, 960, &OPUS_SILENT_20MS),
            Packet::new_from_slice(1, 1920, 960, &OPUS_SILENT_20MS),
        ];
        let target = Duration::from_millis(50);
        let mut stream = opus_stream(packets, 0, Some(target));
        let mut pcm = Vec::new();

        let pts = stream.decode_next(&mut pcm).expect("decodes");
        assert_eq!(pts, Some(target));
        assert_eq!(pcm.len(), 480);
        assert_eq!(stream.decode_next(&mut pcm).expect("eof"), None);
    }

    #[test]
    fn opus_decode_next_skips_pre_skip_zero_sample_packet() {
        let packets = vec![
            Packet::new_from_slice(1, 0, 960, &OPUS_SILENT_20MS),
            Packet::new_from_slice(1, 960, 960, &OPUS_SILENT_20MS),
        ];
        let mut stream = opus_stream(packets, 960, None);
        let mut pcm = Vec::new();

        let pts = stream.decode_next(&mut pcm).expect("decodes");
        assert_eq!(pts, Some(Duration::from_millis(20)));
        assert_eq!(pcm.len(), 960);
    }

    #[test]
    fn opus_decode_next_reaches_eof_when_all_packets_precede_target() {
        let packets = vec![
            Packet::new_from_slice(1, 0, 960, &OPUS_SILENT_20MS),
            Packet::new_from_slice(1, 960, 960, &OPUS_SILENT_20MS),
        ];
        let mut stream = opus_stream(packets, 0, Some(Duration::from_millis(50)));
        let mut pcm = Vec::new();

        assert_eq!(stream.decode_next(&mut pcm).expect("eof"), None);
        assert_eq!(pcm, [] as [f32; 0]);
        assert_eq!(stream.seek_target, None);
    }
}

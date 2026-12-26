use std::collections::VecDeque;

use symphonia::core::{
    formats::{FORMAT_ID_NULL, FormatInfo, MediaInfo, SeekedTo, Track},
    meta::{Metadata, MetadataLog},
    packet::Packet,
};

use super::*;

/// RFC 6716 20 ms fullband mono Opus silence frame (960 samples at 48 kHz).
const OPUS_SILENT_20MS: [u8; 3] = [0xf8, 0xff, 0xfe];

const STUB_FORMAT_INFO: FormatInfo = FormatInfo {
    format: FORMAT_ID_NULL,
    short_name: "stub",
    long_name: "stub",
};

struct StubReader {
    packets: VecDeque<Packet>,
    tracks: Vec<Track>,
    media_info: MediaInfo,
    metadata: MetadataLog,
}

impl StubReader {
    fn new(packets: Vec<Packet>) -> Self {
        Self {
            packets: packets.into(),
            tracks: Vec::new(),
            media_info: MediaInfo::new(),
            metadata: MetadataLog::default(),
        }
    }
}

impl FormatReader for StubReader {
    fn format_info(&self) -> &FormatInfo {
        &STUB_FORMAT_INFO
    }

    fn media_info(&self) -> &MediaInfo {
        &self.media_info
    }

    fn metadata(&mut self) -> Metadata<'_> {
        self.metadata.metadata()
    }

    fn seek(&mut self, _mode: SeekMode, _to: SeekTo) -> symphonia::core::errors::Result<SeekedTo> {
        Err(SymphoniaError::Unsupported("stub reader"))
    }

    fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    fn next_packet(&mut self) -> symphonia::core::errors::Result<Option<Packet>> {
        Ok(self.packets.pop_front())
    }

    fn into_inner<'s>(self: Box<Self>) -> MediaSourceStream<'s>
    where
        Self: 's,
    {
        unreachable!("stub reader has no media source")
    }
}

fn opus_stream(packets: Vec<Packet>, pre_skip: u16, seek_target: Option<Duration>) -> OpusStream {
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
        time_base: TimeBase::try_from_recip(OPUS_RATE).expect("OPUS_RATE is non-zero"),
        duration: None,
        seek_target,
    }
}

#[test]
fn time_to_duration_clamps_negative_times_and_scales_timestamps() {
    assert_eq!(
        symphonia_time_to_duration(Time::try_new(-1, 500_000_000).expect("time")),
        Duration::ZERO
    );
    assert_eq!(
        symphonia_time_to_duration(Time::try_new(-2, 0).expect("time")),
        Duration::ZERO
    );
    let time_base = TimeBase::try_from_recip(48_000).expect("non-zero");
    assert_eq!(
        time_to_duration(time_base, Timestamp::from(72_000_i64)),
        Duration::from_millis(1500)
    );
}

#[test]
fn opus_decode_next_skips_pre_target_packets_in_one_call() {
    let packets = vec![
        Packet::new(
            1,
            Timestamp::from(0_i64),
            SymphoniaDuration::from(960_u64),
            OPUS_SILENT_20MS,
        ),
        Packet::new(
            1,
            Timestamp::from(960_i64),
            SymphoniaDuration::from(960_u64),
            OPUS_SILENT_20MS,
        ),
        Packet::new(
            1,
            Timestamp::from(1920_i64),
            SymphoniaDuration::from(960_u64),
            OPUS_SILENT_20MS,
        ),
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
        Packet::new(
            1,
            Timestamp::from(0_i64),
            SymphoniaDuration::from(960_u64),
            OPUS_SILENT_20MS,
        ),
        Packet::new(
            1,
            Timestamp::from(960_i64),
            SymphoniaDuration::from(960_u64),
            OPUS_SILENT_20MS,
        ),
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
        Packet::new(
            1,
            Timestamp::from(0_i64),
            SymphoniaDuration::from(960_u64),
            OPUS_SILENT_20MS,
        ),
        Packet::new(
            1,
            Timestamp::from(960_i64),
            SymphoniaDuration::from(960_u64),
            OPUS_SILENT_20MS,
        ),
    ];
    let mut stream = opus_stream(packets, 0, Some(Duration::from_millis(50)));
    let mut pcm = Vec::new();

    assert_eq!(stream.decode_next(&mut pcm).expect("eof"), None);
    assert_eq!(pcm, [] as [f32; 0]);
    assert_eq!(stream.seek_target, None);
}

#[test]
fn open_rejects_fifo_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("track.wav");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo failed");

    let (tx, rx) = std::sync::mpsc::channel();
    let fifo_for_thread = fifo.clone();
    let handle = std::thread::spawn(move || {
        let _ = tx.send(DecodedAudio::open(&fifo_for_thread).err());
    });
    if let Ok(err) = rx.recv_timeout(Duration::from_secs(1)) {
        handle.join().unwrap();
        assert!(
            matches!(err, Some(DecodeError::Io(ref io_err)) if io_err.kind() == io::ErrorKind::InvalidInput),
            "FIFO must fail with Io(InvalidInput), got {err:?}"
        );
    } else {
        panic!("DecodedAudio::open blocked on writerless FIFO");
    }
}

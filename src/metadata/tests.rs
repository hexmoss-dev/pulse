use std::fs;

use super::*;

#[test]
fn identical_embedded_covers_share_one_cached_file() {
    let dir = tempfile::tempdir().unwrap();
    let cover = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut bytes = id3v2_tag(&[
        id3v2_text_frame(*b"TIT2", "Track"),
        id3v2_apic_frame("image/png", 3, &cover),
    ]);
    bytes.extend_from_slice(&test_flac_bytes(&[]));
    let a = dir.path().join("01.flac");
    let b = dir.path().join("02.flac");
    fs::write(&a, &bytes).unwrap();
    fs::write(&b, &bytes).unwrap();

    let meta_a = read_track_meta(&a, Some(dir.path()));
    let meta_b = read_track_meta(&b, Some(dir.path()));
    let path_a = meta_a
        .cover
        .expect("cover a")
        .cached_path
        .expect("cached a");
    let path_b = meta_b
        .cover
        .expect("cover b")
        .cached_path
        .expect("cached b");
    assert_eq!(path_a, path_b);
    let cover_files = fs::read_dir(dir.path().join("covers"))
        .unwrap()
        .flatten()
        .count();
    assert_eq!(cover_files, 1);
}

#[test]
fn dedup_batch_shares_cover_arc_and_cached_path_across_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let cover = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut bytes = id3v2_tag(&[
        id3v2_text_frame(*b"TIT2", "Album Track"),
        id3v2_apic_frame("image/png", 3, &cover),
    ]);
    bytes.extend_from_slice(&test_flac_bytes(&[]));
    let a = dir.path().join("01.flac");
    let b = dir.path().join("02.flac");
    fs::write(&a, &bytes).unwrap();
    fs::write(&b, &bytes).unwrap();

    let mut seen = CoverDedupCache::new();
    let meta_a = read_track_meta_dedup(&a, Some(dir.path()), &mut seen);
    let meta_b = read_track_meta_dedup(&b, Some(dir.path()), &mut seen);
    let cover_a = meta_a.cover.expect("cover a");
    let cover_b = meta_b.cover.expect("cover b");
    assert!(Arc::ptr_eq(&cover_a.bytes, &cover_b.bytes));
    assert_eq!(cover_a.cached_path, cover_b.cached_path);
    assert_eq!(seen.len(), 1);
}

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

#[test]
fn flac_with_prepended_id3v2_preserves_external_tags_and_cover() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fallback-name.flac");
    let cover = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut bytes = id3v2_tag(&[
        id3v2_text_frame(*b"TIT2", "Solar Drift"),
        id3v2_text_frame(*b"TPE1", "North Star"),
        id3v2_text_frame(*b"TALB", "Horizon"),
        id3v2_apic_frame("image/png", 3, &cover),
    ]);
    bytes.extend_from_slice(&test_flac_bytes(&[]));
    fs::write(&path, bytes).unwrap();

    let meta = read_track_meta(&path, Some(dir.path()));
    assert_eq!(meta.title, "Solar Drift");
    assert_eq!(meta.artist.as_deref(), Some("North Star"));
    assert_eq!(meta.album.as_deref(), Some("Horizon"));
    assert_eq!(meta.duration, Some(Duration::from_secs(1)));
    let art = meta.cover.expect("front cover should be preserved");
    assert_eq!(art.bytes.as_ref(), &cover);
    assert!(art.cached_path.is_some());
}

#[test]
fn newer_revision_overrides_earlier_while_filling_missing_fields() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fallback-name.flac");
    let cover = [0x89, b'P', b'N', b'G', 0x01, 0x02, 0x03, 0x04];
    let mut bytes = id3v2_tag(&[
        id3v2_text_frame(*b"TIT2", "Older Title"),
        id3v2_text_frame(*b"TPE1", "ID3 Artist"),
        id3v2_text_frame(*b"TALB", "ID3 Album"),
        id3v2_apic_frame("image/png", 3, &cover),
    ]);
    bytes.extend_from_slice(&test_flac_bytes(&["TITLE=Container Title"]));
    fs::write(&path, bytes).unwrap();

    let meta = read_track_meta(&path, Some(dir.path()));
    assert_eq!(meta.title, "Container Title");
    assert_eq!(meta.artist.as_deref(), Some("ID3 Artist"));
    assert_eq!(meta.album.as_deref(), Some("ID3 Album"));
    let art = meta.cover.expect("cover art from earlier revision");
    assert_eq!(art.bytes.as_ref(), &cover);
}

fn id3v2_tag(frames: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = frames.iter().flatten().copied().collect();
    let size = u32::try_from(body.len()).unwrap();
    let syncsafe = [
        ((size >> 21) & 0x7f) as u8,
        ((size >> 14) & 0x7f) as u8,
        ((size >> 7) & 0x7f) as u8,
        (size & 0x7f) as u8,
    ];
    let mut out = Vec::with_capacity(10 + body.len());
    out.extend_from_slice(b"ID3");
    out.extend_from_slice(&[3, 0, 0]);
    out.extend_from_slice(&syncsafe);
    out.extend_from_slice(&body);
    out
}

fn id3v2_text_frame(id: [u8; 4], value: &str) -> Vec<u8> {
    let mut payload = Vec::with_capacity(1 + value.len());
    payload.push(0);
    payload.extend_from_slice(value.as_bytes());
    id3v2_frame(id, &payload)
}

fn id3v2_apic_frame(mime: &str, picture_type: u8, data: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(mime.len() + data.len() + 4);
    payload.push(0);
    payload.extend_from_slice(mime.as_bytes());
    payload.push(0);
    payload.push(picture_type);
    payload.push(0);
    payload.extend_from_slice(data);
    id3v2_frame(*b"APIC", &payload)
}

fn id3v2_frame(id: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let size = u32::try_from(payload.len()).unwrap();
    let mut out = Vec::with_capacity(10 + payload.len());
    out.extend_from_slice(&id);
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(payload);
    out
}

fn test_flac_bytes(vorbis_comments: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");

    let mut streaminfo = Vec::with_capacity(34);
    streaminfo.extend_from_slice(&4096_u16.to_be_bytes());
    streaminfo.extend_from_slice(&4096_u16.to_be_bytes());
    streaminfo.extend_from_slice(&[0; 6]);
    let sample_rate = 44_100_u64;
    let bits_minus_one = 15_u64;
    let packed = (sample_rate << 44) | (bits_minus_one << 36) | sample_rate;
    streaminfo.extend_from_slice(&packed.to_be_bytes());
    streaminfo.extend_from_slice(&[0; 16]);
    push_flac_block(&mut out, 0, vorbis_comments.is_empty(), &streaminfo);

    if !vorbis_comments.is_empty() {
        let vendor = b"test";
        let mut comment_block = Vec::new();
        comment_block.extend_from_slice(&u32::try_from(vendor.len()).unwrap().to_le_bytes());
        comment_block.extend_from_slice(vendor);
        comment_block
            .extend_from_slice(&u32::try_from(vorbis_comments.len()).unwrap().to_le_bytes());
        for entry in vorbis_comments {
            comment_block.extend_from_slice(&u32::try_from(entry.len()).unwrap().to_le_bytes());
            comment_block.extend_from_slice(entry.as_bytes());
        }
        push_flac_block(&mut out, 4, true, &comment_block);
    }

    let header = [0xff, 0xf8, 0xc9, 0x08, 0x00];
    out.extend_from_slice(&header);
    out.push(flac_crc8(&header));
    out.extend_from_slice(&[0; 8]);
    out
}

fn push_flac_block(out: &mut Vec<u8>, block_type: u8, is_last: bool, body: &[u8]) {
    let len = u32::try_from(body.len()).unwrap();
    out.push(block_type | if is_last { 0x80 } else { 0 });
    out.extend_from_slice(&len.to_be_bytes()[1..]);
    out.extend_from_slice(body);
}

fn flac_crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0_u8;
    for &byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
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

#[test]
fn read_track_meta_rejects_fifo_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("pipe-song.mp3");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo failed");

    let (tx, rx) = std::sync::mpsc::channel();
    let fifo_for_thread = fifo.clone();
    let handle = std::thread::spawn(move || {
        let _ = tx.send(read_track_meta(&fifo_for_thread, None));
    });
    if let Ok(meta) = rx.recv_timeout(Duration::from_secs(1)) {
        handle.join().unwrap();
        assert_eq!(meta.title, "pipe-song");
        assert!(meta.duration.is_none());
    } else {
        drop(std::fs::OpenOptions::new().write(true).open(&fifo));
        let _ = handle.join();
        panic!("read_track_meta blocked on writerless FIFO");
    }
}

use std::io::Write;

use super::*;

const MP3_HEADER: [u8; 4] = [0xff, 0xfb, 0x90, 0xc0];
const MP3_FRAME_BYTES: usize = 417;

fn mp3_frame(main_data_begin: u16) -> Vec<u8> {
    let mut frame = MP3_HEADER.to_vec();
    frame.resize(MP3_FRAME_BYTES, 0);
    let bytes = (main_data_begin << 7).to_be_bytes();
    frame[4] = bytes[0];
    frame[5] = bytes[1];
    frame
}

fn write_temp_mp3(bytes: &[u8]) -> tempfile::NamedTempFile {
    let mut file = tempfile::Builder::new()
        .suffix(".mp3")
        .tempfile()
        .expect("temp mp3 created");
    file.write_all(bytes).expect("temp mp3 written");
    file.flush().expect("temp mp3 flushed");
    file
}

fn seeked_mp3_state(bytes: &[u8]) -> (tempfile::NamedTempFile, WorkerState, EngineShared) {
    let file = write_temp_mp3(bytes);
    let mut audio = DecodedAudio::open(file.path()).expect("opens mp3");
    audio.seek(Duration::from_millis(80)).expect("seeks mp3");
    let mut state = WorkerState::new();
    state.audio = Some(audio);
    (file, state, EngineShared::new())
}

#[test]
fn refill_pending_pcm_skips_empty_pre_target_packets_after_seek() {
    let mut bytes = mp3_frame(0).repeat(3);
    bytes.extend(mp3_frame(500));
    bytes.extend(mp3_frame(0));
    let (_file, mut state, shared) = seeked_mp3_state(&bytes);

    assert!(refill_pending_pcm(&mut state, &shared, &|_| {}));
    assert!(!state.eof);
    assert_eq!(state.pending_pcm.len(), 1152 - 72);
}

#[test]
fn refill_pending_pcm_marks_eof_when_pre_target_packets_end_before_target() {
    let mut bytes = mp3_frame(0).repeat(3);
    bytes.extend_from_slice(&mp3_frame(500)[..10]);
    let (_file, mut state, shared) = seeked_mp3_state(&bytes);
    let events = Mutex::new(Vec::new());

    assert!(refill_pending_pcm(&mut state, &shared, &|event| {
        events.lock().expect("event lock").push(event);
    }));
    assert!(state.eof);
    assert!(state.pending_pcm.is_empty());
    assert!(events.lock().expect("event lock").is_empty());
}

#[test]
fn seek_track_preserves_buffered_pcm_and_eof_on_error() {
    let bytes = mp3_frame(0).repeat(3);
    let file = write_temp_mp3(&bytes);
    let audio = DecodedAudio::open(file.path()).expect("opens mp3");
    let mut state = WorkerState::new();
    state.audio = Some(audio);
    state.pending_pcm.extend([0.25_f32, -0.25, 0.5, -0.5]);
    state.eof = true;
    let shared = EngineShared::new();

    seek_track(&mut state, &shared, Duration::from_secs(3_600));

    assert!(
        state.eof,
        "failed seek must preserve eof state instead of resetting it"
    );
    assert_eq!(
        state.pending_pcm.len(),
        4,
        "failed seek must preserve buffered PCM"
    );
}

#[test]
fn push_chunk_discards_trailing_subframe_remnant_at_eof() {
    let mut state = WorkerState::new();
    state.output_spec = (48_000, 2);
    state.eof = true;
    state.pending_pcm.push_back(0.5_f32);
    let shared = EngineShared::new();

    assert!(!push_chunk_to_output(&mut state, &shared));
    assert!(
        state.pending_pcm.is_empty(),
        "trailing partial frame at EOF must clear so TrackEnded can fire"
    );
}

#[test]
fn handle_or_defer_seek_coalesces_consecutive_seeks_and_clears_on_stop() {
    let mut state = WorkerState::new();
    let shared = EngineShared::new();
    let mut pending = None;

    assert!(handle_or_defer_seek(
        &mut state,
        &shared,
        EngineCommand::Seek(Duration::from_secs(2)),
        &mut pending,
        &|_| {}
    ));
    assert!(handle_or_defer_seek(
        &mut state,
        &shared,
        EngineCommand::Seek(Duration::from_secs(6)),
        &mut pending,
        &|_| {}
    ));
    assert_eq!(pending, Some(Duration::from_secs(6)));

    // Pause flushes any pending seek before changing state.
    assert!(handle_or_defer_seek(
        &mut state,
        &shared,
        EngineCommand::Pause,
        &mut pending,
        &|_| {}
    ));
    assert_eq!(pending, None);

    // Stop discards an unapplied seek.
    assert!(handle_or_defer_seek(
        &mut state,
        &shared,
        EngineCommand::Seek(Duration::from_secs(4)),
        &mut pending,
        &|_| {}
    ));
    assert!(handle_or_defer_seek(
        &mut state,
        &shared,
        EngineCommand::Stop,
        &mut pending,
        &|_| {}
    ));
    assert_eq!(pending, None);
}

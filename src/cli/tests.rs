use std::path::{Path, PathBuf};

use super::{early_exit, parse_arguments};
use crate::{Message, config::OpenMode};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn bare_paths_leave_open_mode_unset_and_resolve_against_cwd() {
    let cwd = Path::new("/music/album");
    let messages = parse_arguments(
        &args(&[
            "01-intro.flac",
            "/abs/02-main.mp3",
            "file:///music/03%20outro.ogg",
            "https://example.com/stream.ogg",
        ]),
        Some(cwd),
    );
    assert_eq!(messages.len(), 1);
    assert!(matches!(
        &messages[0],
        Message::OpenExternal { paths, mode: None }
            if paths == &[
                PathBuf::from("/music/album/01-intro.flac"),
                PathBuf::from("/abs/02-main.mp3"),
                PathBuf::from("/music/03 outro.ogg"),
            ]
    ));
}

#[test]
fn replace_and_append_flags_override_mode_with_last_flag_winning() {
    let cwd = Path::new("/music");
    let append_msgs = parse_arguments(&args(&["--append", "track.flac"]), Some(cwd));
    assert!(matches!(
        append_msgs.as_slice(),
        [Message::OpenExternal {
            paths,
            mode: Some(OpenMode::Append)
        }] if paths == &[PathBuf::from("/music/track.flac")]
    ));

    let replace_msgs = parse_arguments(
        &args(&["--append", "--replace", "dir", "--", "-leading-dash.wav"]),
        Some(cwd),
    );
    assert!(matches!(
        replace_msgs.as_slice(),
        [Message::OpenExternal {
            paths,
            mode: Some(OpenMode::Replace)
        }] if paths == &[
            PathBuf::from("/music/dir"),
            PathBuf::from("/music/-leading-dash.wav"),
        ]
    ));
}

#[test]
fn empty_or_flags_only_arguments_emit_no_open_message() {
    assert!(parse_arguments(&[], None).is_empty());
    assert!(parse_arguments(&args(&["--replace"]), Some(Path::new("/music"))).is_empty());
    assert!(parse_arguments(&args(&["--append", "--unknown"]), None).is_empty());
    assert!(parse_arguments(&args(&["https://example.com/live.ogg"]), None).is_empty());
}

#[test]
fn help_and_version_exit_early_unless_after_double_dash() {
    let help = early_exit(&args(&["--help"])).expect("--help output");
    assert!(help.contains("Usage: pulse"));
    assert!(help.contains("--replace"));
    assert!(help.contains("--append"));
    assert!(early_exit(&args(&["-h"])).is_some());

    let version = early_exit(&args(&["--version"])).expect("--version output");
    assert!(version.contains(env!("CARGO_PKG_VERSION")));
    assert!(early_exit(&args(&["-V"])).is_some());

    assert!(early_exit(&args(&["--", "--help"])).is_none());
    assert!(early_exit(&args(&["track.flac"])).is_none());
}

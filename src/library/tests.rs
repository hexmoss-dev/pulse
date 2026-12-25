use super::*;

#[test]
fn natural_ordering_sorts_track_numbers_by_value() {
    let mut names = [
        "10-finale.flac",
        "2-intro.flac",
        "1-prelude.flac",
        "02-alt.flac",
    ];
    names.sort_by(|a, b| natural_str_cmp(a, b));
    assert_eq!(
        names,
        [
            "1-prelude.flac",
            "2-intro.flac",
            "02-alt.flac",
            "10-finale.flac"
        ]
    );
}

#[test]
fn collects_only_audio_files_from_nested_folders_in_natural_order() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("disc2");
    fs::create_dir_all(&nested).unwrap();
    for name in ["10.flac", "2.mp3", "notes.txt", "cover.jpg", "1.opus"] {
        fs::write(dir.path().join(name), b"").unwrap();
    }
    fs::write(nested.join("1.wav"), b"").unwrap();
    fs::write(nested.join("readme.md"), b"").unwrap();

    let paths = collect_audio_paths(&[dir.path().to_path_buf()]);
    let names: Vec<String> = paths.iter().map(|path| file_name_lossy(path)).collect();
    assert_eq!(names, ["1.opus", "2.mp3", "10.flac", "1.wav"]);
}

#[test]
fn audio_extension_matching_is_case_insensitive() {
    assert!(is_audio_file(Path::new("Track.FLAC")));
    assert!(is_audio_file(Path::new("song.Opus")));
    assert!(!is_audio_file(Path::new("notes.txt")));
    assert!(!is_audio_file(Path::new("README")));
}

#[test]
fn stable_hash_is_deterministic() {
    assert_eq!(
        stable_hash(b"/music/track.flac"),
        stable_hash(b"/music/track.flac")
    );
    assert_ne!(stable_hash(b"/music/a.flac"), stable_hash(b"/music/b.flac"));
}

#[cfg(unix)]
#[test]
fn collect_audio_paths_avoids_symlink_loop_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("album");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("01.flac"), b"").unwrap();
    std::os::unix::fs::symlink(dir.path(), sub.join("loop")).unwrap();

    let paths = collect_audio_paths(&[dir.path().to_path_buf()]);
    assert_eq!(paths.len(), 1, "symlink cycle duplicated tracks: {paths:?}");
}

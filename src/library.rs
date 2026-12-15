//! Audio file recognition, folder traversal, URI parsing, and natural ordering.

use std::{
    cmp::Ordering,
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

const MAX_FOLDER_DEPTH: usize = 8;

/// File extensions accepted by Pulse's decoders.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "aac", "alac", "flac", "m4a", "mka", "mp3", "mp4", "oga", "ogg", "opus", "wav", "webm",
];

/// Returns whether `path` has a supported audio filename extension.
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            AUDIO_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// Converts a command-line argument or `file://` URI into a filesystem path.
pub fn path_of(argument: &str) -> Option<PathBuf> {
    if argument.is_empty() {
        return None;
    }
    if argument.contains("://") {
        meridian_desktop::exec::path_of_uri(argument)
    } else {
        Some(PathBuf::from(argument))
    }
}

/// Expands a list of files and folders into naturally ordered audio file paths.
pub fn collect_audio_paths(inputs: &[PathBuf]) -> Vec<PathBuf> {
    let mut collected = Vec::new();
    let mut visited_dirs = HashSet::new();
    for input in inputs {
        if input.is_dir() {
            collect_dir(input, 0, &mut visited_dirs, &mut collected);
        } else if input.is_file() && is_audio_file(input) {
            collected.push(input.clone());
        }
    }
    collected
}

#[cfg(unix)]
fn dir_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn dir_identity(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok()
}

#[cfg(unix)]
type DirKey = (u64, u64);
#[cfg(not(unix))]
type DirKey = PathBuf;

fn collect_dir(dir: &Path, depth: usize, visited: &mut HashSet<DirKey>, out: &mut Vec<PathBuf>) {
    if depth > MAX_FOLDER_DEPTH {
        return;
    }
    if let Some(key) = dir_identity(dir)
        && !visited.insert(key)
    {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
        } else if path.is_file() && is_audio_file(&path) {
            files.push(path);
        }
    }
    files.sort_by(|left, right| natural_path_cmp(left, right));
    subdirs.sort_by(|left, right| natural_path_cmp(left, right));
    out.extend(files);
    for subdir in subdirs {
        collect_dir(&subdir, depth + 1, visited, out);
    }
}

/// Compares two paths by their filenames in natural numeric order.
pub fn natural_path_cmp(left: &Path, right: &Path) -> Ordering {
    let left_name = file_name_lossy(left);
    let right_name = file_name_lossy(right);
    natural_str_cmp(&left_name, &right_name).then_with(|| left.cmp(right))
}

/// Natural case-insensitive comparison that orders embedded digit runs by value.
pub fn natural_str_cmp(left: &str, right: &str) -> Ordering {
    let mut a = left.as_bytes();
    let mut b = right.as_bytes();
    while !a.is_empty() && !b.is_empty() {
        if a[0].is_ascii_digit() && b[0].is_ascii_digit() {
            let (num_a, rest_a) = split_digits(a);
            let (num_b, rest_b) = split_digits(b);
            let cmp = cmp_digit_runs(num_a, num_b);
            if cmp != Ordering::Equal {
                return cmp;
            }
            a = rest_a;
            b = rest_b;
        } else {
            let cmp = a[0].to_ascii_lowercase().cmp(&b[0].to_ascii_lowercase());
            if cmp != Ordering::Equal {
                return cmp;
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}

fn split_digits(bytes: &[u8]) -> (&[u8], &[u8]) {
    let len = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    bytes.split_at(len)
}

fn trim_leading_zeros(run: &[u8]) -> &[u8] {
    let zeros = run.iter().take_while(|&&byte| byte == b'0').count();
    &run[zeros..]
}

fn cmp_digit_runs(left: &[u8], right: &[u8]) -> Ordering {
    let a = trim_leading_zeros(left);
    let b = trim_leading_zeros(right);
    a.len()
        .cmp(&b.len())
        .then_with(|| a.cmp(b))
        .then_with(|| left.len().cmp(&right.len()))
}

/// Human-readable display stem for a file path when tags are unavailable.
pub fn fallback_title(path: &Path) -> String {
    path.file_stem().or_else(|| path.file_name()).map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

pub fn file_name_lossy(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Deterministic 64-bit FNV-1a hash for stable on-disk cache filenames.
pub fn stable_hash(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    bytes.iter().fold(OFFSET_BASIS, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
mod tests {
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
}

//! Command-line and external open target parsing (`--replace`, `--append`, and
//! `cwd`-relative path resolution).

use std::path::{Path, PathBuf};

use meridian_toolkit::OpenTarget;

use crate::{Message, config::OpenMode};

const HELP_TEXT: &str = "\
Usage: pulse [OPTIONS] [PATH|URI...]

Play audio files and folders.

Options:
      --replace     Replace the playlist with the given paths
      --append      Append the given paths to the playlist
  -h, --help        Print help and exit
  -V, --version     Print version and exit

Examples:
  pulse
  pulse --replace ~/Music/Album
  pulse --append track.flac
";

/// Handles `-h`/`--help` and `-V`/`--version` before connecting to a display.
pub fn early_exit(arguments: &[String]) -> Option<String> {
    for arg in arguments {
        match arg.as_str() {
            "--" => break,
            "-h" | "--help" => return Some(HELP_TEXT.to_owned()),
            "-V" | "--version" => return Some(format!("pulse {}\n", env!("CARGO_PKG_VERSION"))),
            _ => {}
        }
    }
    None
}

/// Parses command-line arguments (or `org.freedesktop.Application::Open` URIs)
/// relative to `cwd`, honoring `--replace` and `--append` overrides.
pub fn parse_arguments(arguments: &[String], cwd: Option<&Path>) -> Vec<Message> {
    let mut mode: Option<OpenMode> = None;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut literal = false;

    for arg in arguments {
        if !literal {
            match arg.as_str() {
                "--" => {
                    literal = true;
                    continue;
                }
                "--replace" => {
                    mode = Some(OpenMode::Replace);
                    continue;
                }
                "--append" => {
                    mode = Some(OpenMode::Append);
                    continue;
                }
                other if other.starts_with('-') => {
                    tracing::debug!("ignoring unknown command-line option {other}");
                    continue;
                }
                _ => {}
            }
        }
        if arg.is_empty() {
            continue;
        }
        if let Some(path) = OpenTarget::of_argument_in(arg, cwd).local_path() {
            paths.push(path);
        }
    }

    if paths.is_empty() {
        Vec::new()
    } else {
        vec![Message::OpenExternal { paths, mode }]
    }
}

#[cfg(test)]
mod tests;

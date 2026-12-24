//! Command-line and external open target parsing (`--replace`, `--append`, and
//! `cwd`-relative path resolution).

use std::path::{Path, PathBuf};

use meridian_toolkit::OpenTarget;

use crate::{Message, config::OpenMode};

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

//! Persistent user preferences stored in `$XDG_CONFIG_HOME/org.hexmoss.Pulse/config.toml`
//! via `meridian_toolkit::settings`.

use meridian_toolkit::settings::{Choices, Group, Keys, Settings};
use serde::{Deserialize, Serialize};

/// How externally opened files and folders modify the active queue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Choices)]
#[serde(rename_all = "kebab-case")]
pub enum OpenMode {
    #[default]
    Replace,
    Append,
}

impl OpenMode {
    pub const fn replaces(self) -> bool {
        matches!(self, Self::Replace)
    }
}

/// User-facing preferences persisted in `config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Keys)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    /// How externally opened files and folders update the playback queue.
    pub open_mode: OpenMode,
    /// Keep the running window in the background when external opens deliver tracks.
    pub keep_in_background: bool,
}

impl Group for Config {
    const NAME: &'static str = "config";
}

/// Opens Pulse's settings store in `$XDG_CONFIG_HOME/org.hexmoss.Pulse`.
pub fn app_settings() -> Settings {
    Settings::of(crate::ID)
}

/// Loads the current configuration group, falling back to defaults on missing or invalid keys.
pub fn load(settings: &Settings) -> Config {
    settings.get::<Config>()
}

/// Persists `next` atomically on the settings background writer thread.
pub fn save(settings: &Settings, next: Config) {
    settings.change(move |slot: &mut Config| *slot = next);
}

#[cfg(test)]
mod tests;

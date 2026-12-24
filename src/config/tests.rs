use std::fs;

use meridian_toolkit::settings::Settings;

use super::*;

fn save_and_wait(settings: &Settings, next: Config) {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    save(settings, next);
    settings.change(move |_: &mut Config| {
        let _ = tx.send(());
    });
    rx.recv().expect("settings writer flushed");
}

#[test]
fn defaults_match_replace_and_foreground() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings::in_folder(dir.path());
    let config = load(&settings);
    assert_eq!(config.open_mode, OpenMode::Replace);
    assert!(config.open_mode.replaces());
    assert!(!config.keep_in_background);
}

#[test]
fn atomic_save_writes_kebab_case_toml_and_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings::in_folder(dir.path());
    let updated = Config {
        open_mode: OpenMode::Append,
        keep_in_background: true,
    };
    save_and_wait(&settings, updated.clone());

    let file = dir.path().join("config").join("config.toml");
    let text = fs::read_to_string(&file).expect("config.toml written");
    assert!(text.contains("open-mode = \"append\""), "got:\n{text}");
    assert!(text.contains("keep-in-background = true"), "got:\n{text}");
    assert_eq!(load(&settings), updated);

    // Reverting back to defaults removes non-default keys cleanly.
    save_and_wait(&settings, Config::default());
    assert_eq!(load(&settings), Config::default());
}

#[test]
fn invalid_values_in_config_toml_fall_back_to_defaults_per_key() {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.toml"),
        "open-mode = \"unknown\"\nkeep-in-background = true\n",
    )
    .unwrap();

    let settings = Settings::in_folder(dir.path());
    let loaded = load(&settings);
    assert_eq!(loaded.open_mode, OpenMode::Replace);
    assert!(loaded.keep_in_background);
}

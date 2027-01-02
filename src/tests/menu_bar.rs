use std::path::Path;

use meridian_toolkit::testing::AppDriver;

use super::{queued_ids, write_wav};
use crate::{Message, Pulse, app_about, mpris::PlaybackStatus, queue::RepeatMode, tr};

struct ItemInfo {
    id: u32,
    enabled: bool,
    destructive: bool,
    toggle: String,
    accelerator: Option<String>,
}

fn menu_driver(dir: &Path) -> AppDriver<Pulse> {
    let state_file = dir.join("state.json");
    let cache_dir = dir.join("cache");
    AppDriver::with_about(app_about(), 360.0, 720.0, move |sender| {
        Pulse::new_for_test(sender, state_file, cache_dir)
    })
}

fn loaded_driver(dir: &Path, names: &[&str]) -> (AppDriver<Pulse>, Vec<u64>) {
    let paths = names.iter().map(|name| write_wav(dir, name, 2)).collect();
    let mut driver = menu_driver(dir);
    driver.send(Message::OpenPaths {
        paths,
        replace: true,
    });
    let expected = names.len();
    driver.run_until("tracks queued", |d| {
        d.with(|p| p.queue.len() == expected && p.is_playing())
    });
    let ids = queued_ids(&driver);
    (driver, ids)
}

fn find_item(driver: &AppDriver<Pulse>, menu_label: &str, item_label: &str) -> ItemInfo {
    let snapshot = driver.app_menu_snapshot().expect("global menu snapshot");
    let menu = snapshot
        .menus
        .iter()
        .find(|m| m.label == menu_label)
        .unwrap_or_else(|| panic!("menu {menu_label:?} missing"));
    let item = menu
        .items
        .iter()
        .find(|i| i.label == item_label)
        .unwrap_or_else(|| panic!("item {item_label:?} missing in {menu_label:?}"));
    ItemInfo {
        id: item.id,
        enabled: item.enabled,
        destructive: item.destructive,
        toggle: format!("{:?}", item.toggle),
        accelerator: item.accelerator.clone(),
    }
}

fn find_submenu_item(
    driver: &AppDriver<Pulse>,
    menu_label: &str,
    submenu_label: &str,
    item_label: &str,
) -> ItemInfo {
    let snapshot = driver.app_menu_snapshot().expect("global menu snapshot");
    let menu = snapshot
        .menus
        .iter()
        .find(|m| m.label == menu_label)
        .unwrap_or_else(|| panic!("menu {menu_label:?} missing"));
    let submenu = menu
        .items
        .iter()
        .find(|i| i.label == submenu_label)
        .unwrap_or_else(|| panic!("submenu {submenu_label:?} missing in {menu_label:?}"));
    parse_debug_item(&format!("{:?}", submenu.kind), submenu_label, item_label)
}

fn parse_debug_item(debug: &str, submenu_label: &str, item_label: &str) -> ItemInfo {
    let needle = format!(", label: {item_label:?},");
    let pos = debug
        .find(&needle)
        .unwrap_or_else(|| panic!("item {item_label:?} missing in {submenu_label:?}: {debug}"));
    let before = &debug[..pos];
    let id_start = before.rfind("id: ").map_or_else(
        || panic!("missing id before {item_label:?} in {debug}"),
        |idx| idx + 4,
    );
    let id: u32 = before[id_start..]
        .parse()
        .unwrap_or_else(|err| panic!("invalid id in {debug}: {err}"));
    let after = &debug[pos..];
    let entry = after.split_once('}').map_or(after, |(item, _)| item);
    let toggle = entry
        .split_once("toggle: ")
        .and_then(|(_, rest)| rest.split_once(", icon:"))
        .map_or_else(
            || panic!("missing toggle for {item_label:?} in {debug}"),
            |(value, _)| value.to_owned(),
        );
    ItemInfo {
        id,
        enabled: entry.contains("enabled: true"),
        destructive: entry.contains("destructive: true"),
        toggle,
        accelerator: None,
    }
}

fn assert_menu_delta(before: &[String], after: &[String], labels: &[String], expected: usize) {
    for text in labels {
        let added = after.iter().filter(|t| *t == text).count()
            - before.iter().filter(|t| *t == text).count();
        assert_eq!(added, expected, "unexpected delta for {text:?} in menu");
    }
}

#[test]
fn snapshot_publishes_app_menu_and_four_top_menus_with_mnemonics() {
    let dir = tempfile::tempdir().unwrap();
    let driver = menu_driver(dir.path());
    let snapshot = driver.app_menu_snapshot().expect("global menu snapshot");

    let headers: Vec<(&str, Option<char>)> = snapshot
        .menus
        .iter()
        .map(|menu| (menu.label.as_str(), menu.mnemonic))
        .collect();
    let expected = [
        (tr!("app-title"), None),
        (tr!("menu-file"), Some('f')),
        (tr!("shortcut-section-playback"), Some('p')),
        (tr!("playlist-heading"), Some('l')),
        (tr!("menu-view"), Some('v')),
    ];
    let expected_refs: Vec<(&str, Option<char>)> = expected
        .iter()
        .map(|(label, mnemonic)| (label.as_str(), *mnemonic))
        .collect();
    assert_eq!(headers, expected_refs);

    let prefs = find_item(&driver, &tr!("app-title"), &tr!("action-preferences"));
    assert!(prefs.enabled && prefs.accelerator.as_deref() == Some("Ctrl+,"));
    let open = find_item(&driver, &tr!("menu-file"), &tr!("action-open-files"));
    assert!(open.enabled && open.accelerator.as_deref() == Some("Ctrl+O"));
    let play = find_item(
        &driver,
        &tr!("shortcut-section-playback"),
        &tr!("action-play"),
    );
    assert!(!play.enabled && play.accelerator.as_deref() == Some("Space"));
    let clear = find_item(
        &driver,
        &tr!("playlist-heading"),
        &tr!("action-clear-playlist"),
    );
    assert!(!clear.enabled && clear.destructive && clear.accelerator.as_deref() == Some("Ctrl+L"));
}

#[test]
fn playback_menu_dispatches_transport_and_stop_controls() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = loaded_driver(dir.path(), &["01-alpha.wav", "02-beta.wav"]);
    let playback = tr!("shortcut-section-playback");

    let pause = find_item(&driver, &playback, &tr!("action-pause"));
    assert!(pause.enabled && driver.activate_global_menu_item(pause.id));
    assert!(!driver.with(Pulse::is_playing));

    let play = find_item(&driver, &playback, &tr!("action-play"));
    assert!(play.enabled && driver.activate_global_menu_item(play.id));
    assert!(driver.with(Pulse::is_playing));

    assert!(!find_item(&driver, &playback, &tr!("action-previous")).enabled);
    let next = find_item(&driver, &playback, &tr!("action-next"));
    assert!(next.enabled && driver.activate_global_menu_item(next.id));
    assert_eq!(driver.with(|p| p.queue.current_index()), Some(1));
    assert!(find_item(&driver, &playback, &tr!("action-previous")).enabled);

    let stop = find_item(&driver, &playback, &tr!("action-stop"));
    assert!(stop.enabled && driver.activate_global_menu_item(stop.id));
    assert_eq!(driver.with(|p| p.status), PlaybackStatus::Stopped);
    assert!(!find_item(&driver, &playback, &tr!("action-stop")).enabled);
}

#[test]
fn single_track_disables_previous_and_next_in_playback_menu() {
    let dir = tempfile::tempdir().unwrap();
    let track = write_wav(dir.path(), "01-solo.wav", 8);
    let mut driver = menu_driver(dir.path());
    driver.send(Message::OpenPaths {
        paths: vec![track],
        replace: true,
    });
    driver.run_until("track and waveform ready", |d| {
        d.with(|p| p.queue.len() == 1 && p.current_waveform_bins().is_some())
    });

    // Scrub past RESTART_THRESHOLD (3s) so position > 3s is covered too.
    driver.send(Message::Scrub(0.5, false));
    let playback = tr!("shortcut-section-playback");
    for mode in [RepeatMode::Off, RepeatMode::Queue, RepeatMode::One] {
        driver.send(Message::SetRepeat(mode));
        assert!(
            !find_item(&driver, &playback, &tr!("action-previous")).enabled,
            "Previous menu item must stay disabled for a single track ({mode:?})"
        );
        assert!(
            !find_item(&driver, &playback, &tr!("action-next")).enabled,
            "Next menu item must stay disabled for a single track ({mode:?})"
        );
    }
}

#[test]
fn playback_menu_tracks_shuffle_repeat_stop_after_and_volume() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = loaded_driver(dir.path(), &["01-alpha.wav", "02-beta.wav"]);
    let playback = tr!("shortcut-section-playback");
    let repeat_menu = tr!("menu-repeat");

    let shuffle = find_item(&driver, &playback, &tr!("action-shuffle"));
    assert_eq!(shuffle.toggle, "Checkbox(false)");
    assert!(driver.activate_global_menu_item(shuffle.id));
    assert_eq!(
        find_item(&driver, &playback, &tr!("action-shuffle")).toggle,
        "Checkbox(true)"
    );

    assert_eq!(
        find_submenu_item(&driver, &playback, &repeat_menu, &tr!("action-repeat-off")).toggle,
        "Radio(true)"
    );
    let repeat_one = find_submenu_item(&driver, &playback, &repeat_menu, &tr!("action-repeat-one"));
    assert!(driver.activate_global_menu_item(repeat_one.id));
    assert_eq!(driver.with(|p| p.queue.repeat()), RepeatMode::One);
    assert_eq!(
        find_submenu_item(&driver, &playback, &repeat_menu, &tr!("action-repeat-one")).toggle,
        "Radio(true)"
    );

    let stop_after = find_item(&driver, &playback, &tr!("action-stop-after-current"));
    assert!(stop_after.enabled && driver.activate_global_menu_item(stop_after.id));
    assert_eq!(
        find_item(&driver, &playback, &tr!("action-stop-after-current")).toggle,
        "Checkbox(true)"
    );

    assert!(!find_item(&driver, &playback, &tr!("shortcut-volume-up")).enabled);
    let vol_down = find_item(&driver, &playback, &tr!("shortcut-volume-down"));
    assert!(vol_down.enabled && driver.activate_global_menu_item(vol_down.id));
    assert!(find_item(&driver, &playback, &tr!("shortcut-volume-up")).enabled);

    let mute = find_item(&driver, &playback, &tr!("action-mute"));
    assert!(driver.activate_global_menu_item(mute.id));
    assert!(driver.with(|p| p.muted));
    assert_eq!(
        find_item(&driver, &playback, &tr!("action-mute")).toggle,
        "Checkbox(true)"
    );
}

#[test]
fn playlist_menu_reflects_visibility_selection_bounds_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, ids) = loaded_driver(dir.path(), &["01-a.wav", "02-b.wav", "03-c.wav"]);
    let playlist = tr!("playlist-heading");
    let view = tr!("menu-view");

    assert!(!find_item(&driver, &playlist, &tr!("action-select-tracks")).enabled);
    assert!(!find_item(&driver, &playlist, &tr!("action-select-all")).enabled);
    assert!(!find_item(&driver, &view, &tr!("action-jump-to-current")).enabled);

    let show_pl = find_item(&driver, &view, &tr!("action-show-playlist"));
    assert!(driver.activate_global_menu_item(show_pl.id));
    assert!(driver.with(Pulse::playlist_docked));
    assert_eq!(
        find_item(&driver, &view, &tr!("action-show-playlist")).toggle,
        "Checkbox(true)"
    );
    assert!(find_item(&driver, &view, &tr!("action-jump-to-current")).enabled);

    driver.send(Message::SetSelection(vec![ids[0]]));
    assert!(!find_item(&driver, &playlist, &tr!("action-move-up")).enabled);
    let move_down = find_item(&driver, &playlist, &tr!("action-move-down"));
    assert!(move_down.enabled && driver.activate_global_menu_item(move_down.id));
    assert_eq!(queued_ids(&driver), [ids[1], ids[0], ids[2]]);

    let select_all = find_item(&driver, &playlist, &tr!("action-select-all"));
    assert!(driver.activate_global_menu_item(select_all.id));
    assert!(!find_item(&driver, &playlist, &tr!("action-select-all")).enabled);
    assert!(!find_item(&driver, &playlist, &tr!("action-move-up")).enabled);
    assert!(!find_item(&driver, &playlist, &tr!("action-move-down")).enabled);

    driver.send(Message::SetSelection(vec![ids[2]]));
    let remove = find_item(&driver, &playlist, &tr!("action-remove-selected"));
    assert!(remove.enabled && remove.destructive && driver.activate_global_menu_item(remove.id));
    assert_eq!(driver.with(|p| p.queue.len()), 2);

    let undo = find_item(&driver, &playlist, &tr!("action-undo"));
    assert!(undo.enabled && driver.activate_global_menu_item(undo.id));
    assert_eq!(driver.with(|p| p.queue.len()), 3);
}

#[test]
fn modal_suppresses_activation_and_standalone_playlist_exports_menu_bar() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = loaded_driver(dir.path(), &["01-a.wav", "02-b.wav"]);
    let view = tr!("menu-view");

    let prefs = find_item(&driver, &tr!("app-title"), &tr!("action-preferences"));
    assert!(driver.activate_global_menu_item(prefs.id));
    assert!(driver.with(|p| p.preferences_open));
    assert_eq!(driver.window_count(), 2);
    driver.focus("Keep in Background");
    driver.shortcut("Escape");
    assert!(!driver.with(|p| p.preferences_open));
    assert_eq!(driver.window_count(), 1);

    // An inline confirmation alert suppresses global menu activation on the main window.
    driver.send(Message::ClearQueue);
    let show_id = find_item(&driver, &view, &tr!("action-show-playlist")).id;
    assert!(!driver.activate_global_menu_item(show_id));
    driver.send(Message::DismissConfirm);

    let detach = find_item(&driver, &view, &tr!("action-detach-playlist"));
    assert!(driver.activate_global_menu_item(detach.id));
    assert_eq!(driver.window_count(), 2);

    driver.send(Message::CloseRequested);
    assert!(driver.with(Pulse::playlist_standalone));
    let attach = find_item(&driver, &view, &tr!("action-attach-playlist"));
    assert!(attach.enabled && driver.activate_global_menu_item(attach.id));
    assert!(driver.with(Pulse::playlist_docked));
}

#[test]
fn fallback_window_menu_folds_top_menus_and_clears_them_when_global_menu_active() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = menu_driver(dir.path());
    let top_menus = [
        tr!("menu-file"),
        tr!("shortcut-section-playback"),
        tr!("playlist-heading"),
        tr!("menu-view"),
        tr!("action-preferences"),
    ];

    let before = driver.texts();
    driver.press("Window Menu");
    let after = driver.texts();
    assert_menu_delta(
        &before,
        &after,
        &[tr!("action-open-files"), tr!("action-open-folder")],
        1,
    );
    assert_menu_delta(&before, &after, &top_menus, 1);
    assert_menu_delta(
        &before,
        &after,
        &[tr!("action-add-files"), tr!("action-clear-playlist")],
        0,
    );
    driver.shortcut("Escape");

    driver.set_global_menu_active(true);
    let before_active = driver.texts();
    driver.press("Window Menu");
    let after_active = driver.texts();
    assert_menu_delta(&before_active, &after_active, &top_menus, 0);
    assert_menu_delta(
        &before_active,
        &after_active,
        &[tr!("action-open-files"), tr!("action-open-folder")],
        1,
    );
}

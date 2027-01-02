use meridian_toolkit::global_shortcuts::{BoundShortcut as ToolkitBoundShortcut, ShortcutEvent};

use super::{
    BoundShortcut, GlobalShortcutsEvent, ShortcutAction, map_bound_shortcuts, map_portal_event,
    parent_window_handle, shortcut_specs,
};

#[test]
fn shortcut_action_ids_and_specs_cover_all_actions_without_default_triggers() {
    let specs = shortcut_specs();
    assert_eq!(specs.len(), ShortcutAction::ALL.len());
    for (action, spec) in ShortcutAction::ALL.into_iter().zip(specs) {
        assert_eq!(ShortcutAction::from_id(action.id()), Some(action));
        assert_eq!(spec.id, action.id());
        assert_eq!(spec.description, action.description());
        assert!(
            spec.preferred_trigger.is_none(),
            "shortcut {} must leave preferred_trigger unset",
            action.id()
        );
    }
    assert_eq!(ShortcutAction::from_id("unknown"), None);
}

#[test]
fn repeatable_actions_match_seek_and_volume_controls() {
    for action in ShortcutAction::ALL {
        let expected = matches!(
            action,
            ShortcutAction::SeekForward
                | ShortcutAction::SeekBackward
                | ShortcutAction::VolumeUp
                | ShortcutAction::VolumeDown
        );
        assert_eq!(action.is_repeatable(), expected);
    }
}

#[test]
fn map_bound_shortcuts_filters_unknown_deduplicates_and_fills_empty_descriptions() {
    let raw = vec![
        ToolkitBoundShortcut::new("play", "", "Ctrl+Alt+P"),
        ToolkitBoundShortcut::new("unknown-action", "Ignored", "F12"),
        ToolkitBoundShortcut::new("play", "Duplicate", "Ctrl+Alt+X"),
        ToolkitBoundShortcut::new("next", "Next Track", ""),
    ];
    let mapped = map_bound_shortcuts(raw);
    assert_eq!(
        mapped,
        vec![
            BoundShortcut {
                action: ShortcutAction::Play,
                description: ShortcutAction::Play.description(),
                trigger_description: "Ctrl+Alt+P".to_owned(),
            },
            BoundShortcut {
                action: ShortcutAction::Next,
                description: "Next Track".to_owned(),
                trigger_description: String::new(),
            },
        ]
    );
}

#[test]
fn map_portal_event_translates_triggers_changes_closed_and_ignores_unknown_ids() {
    assert_eq!(
        map_portal_event(ShortcutEvent::Activated {
            shortcut_id: "play".to_owned(),
            timestamp: 10,
            activation_token: None,
        }),
        Some(GlobalShortcutsEvent::Activated(ShortcutAction::Play))
    );
    assert_eq!(
        map_portal_event(ShortcutEvent::Deactivated {
            shortcut_id: "volume-up".to_owned(),
            timestamp: 20,
            activation_token: None,
        }),
        Some(GlobalShortcutsEvent::Deactivated(ShortcutAction::VolumeUp))
    );
    assert_eq!(
        map_portal_event(ShortcutEvent::Activated {
            shortcut_id: "unknown".to_owned(),
            timestamp: 30,
            activation_token: None,
        }),
        None
    );
    assert_eq!(
        map_portal_event(ShortcutEvent::ShortcutsChanged(vec![
            ToolkitBoundShortcut::new("pause", "", "Ctrl+Alt+Space"),
            ToolkitBoundShortcut::new("unknown", "Ignored", "F1"),
        ])),
        Some(GlobalShortcutsEvent::ShortcutsChanged(vec![
            BoundShortcut {
                action: ShortcutAction::Pause,
                description: ShortcutAction::Pause.description(),
                trigger_description: "Ctrl+Alt+Space".to_owned(),
            }
        ]))
    );
    assert_eq!(
        map_portal_event(ShortcutEvent::Closed),
        Some(GlobalShortcutsEvent::Unavailable)
    );
}

#[test]
fn parent_window_handle_returns_none_when_unexported() {
    assert_eq!(parent_window_handle(None), None);
}

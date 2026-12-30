//! The preferences dialog: how opened files change the playlist, keeping the
//! window in the background, and the desktop's global shortcuts.

use meridian_toolkit::{prelude::*, style};

use crate::{
    Message, Pulse,
    config::OpenMode,
    global_shortcuts::{BoundShortcut, GlobalShortcutsStatus},
    tr,
};

pub fn preferences_dialog(pulse: &Pulse) -> View<Message> {
    let keep = pulse.config.keep_in_background;
    let chosen = match pulse.config.open_mode {
        OpenMode::Replace => 0,
        OpenMode::Append => 1,
    };
    let rows: Vec<View<Message>> = vec![
        combo_row(
            tr!("preferences-open-mode"),
            [tr!("open-mode-replace"), tr!("open-mode-append")],
            chosen,
            |at| {
                Message::SetOpenMode(if at == 0 {
                    OpenMode::Replace
                } else {
                    OpenMode::Append
                })
            },
        )
        .subtitle(tr!("preferences-open-mode-description"))
        .into(),
        switch_row(
            tr!("preferences-keep-in-background"),
            keep,
            Message::SetKeepInBackground(!keep),
        )
        .subtitle(tr!("preferences-keep-in-background-description"))
        .into(),
    ];
    let opening = section(tr!("preferences-opening")).rows(rows);
    settings_dialog(
        tr!("action-preferences"),
        Message::SetPreferencesOpen(false),
    )
    .page(
        tr!("preferences-general"),
        [opening, global_shortcuts_section(pulse)],
    )
    .into()
}

fn global_shortcuts_section(pulse: &Pulse) -> Section<Message> {
    let status = pulse.global_shortcuts_state.status;
    let configurable = pulse.can_configure_global_shortcuts();
    let description = match status {
        GlobalShortcutsStatus::Connecting => tr!("global-shortcuts-connecting"),
        GlobalShortcutsStatus::Ready if configurable => tr!("global-shortcuts-ready"),
        GlobalShortcutsStatus::Ready => tr!("global-shortcuts-fixed"),
        GlobalShortcutsStatus::Declined => tr!("global-shortcuts-declined"),
        GlobalShortcutsStatus::Unavailable => tr!("global-shortcuts-unavailable"),
    };
    let mut shown = section(tr!("preferences-global-shortcuts")).description(description);
    if status == GlobalShortcutsStatus::Ready && !pulse.global_shortcuts_state.shortcuts.is_empty()
    {
        shown = shown.rows(shortcut_rows(&pulse.global_shortcuts_state.shortcuts));
    }
    if let Some(actions) = global_shortcuts_actions(status, configurable) {
        shown = shown.content(actions);
    }
    if status == GlobalShortcutsStatus::Declined && pulse.global_shortcuts_state.still_declined {
        shown = shown.content(
            banner(tr!("toast-global-shortcuts-still-declined"))
                .warning()
                .on_dismiss(Message::DismissGlobalShortcutsNotice),
        );
    }
    shown
}

fn shortcut_rows(shortcuts: &[BoundShortcut]) -> Vec<View<Message>> {
    shortcuts
        .iter()
        .map(|shortcut| {
            let trigger = if shortcut.trigger_description.is_empty() {
                label(tr!("global-shortcuts-not-set")).opacity(style::DIM)
            } else {
                label(shortcut.trigger_description.clone())
            };
            list_row(shortcut.description.clone())
                .suffix(trigger)
                .into()
        })
        .collect()
}

fn global_shortcuts_actions(
    status: GlobalShortcutsStatus,
    configurable: bool,
) -> Option<View<Message>> {
    let mut actions: Vec<View<Message>> = Vec::new();
    if configurable {
        actions.push(
            button(tr!("action-configure-shortcuts"))
                .align(Align::Start, Align::Center)
                .on_press(Message::ConfigureGlobalShortcuts)
                .into(),
        );
    }
    if status == GlobalShortcutsStatus::Declined {
        actions.push(
            button(tr!("action-try-again"))
                .align(Align::Start, Align::Center)
                .on_press(Message::RetryGlobalShortcuts)
                .into(),
        );
    }
    match actions.len() {
        0 => None,
        1 => actions.pop(),
        _ => Some(wrap_box(actions).spacing(8.0).into()),
    }
}

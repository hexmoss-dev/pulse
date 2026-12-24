//! The preferences dialog: how opened files change the playlist, keeping the
//! window in the background, and the desktop's global shortcuts.

use meridian_toolkit::prelude::*;

use crate::{Message, Pulse, config::OpenMode, global_shortcuts::GlobalShortcutsStatus, tr};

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
    let configurable = pulse.can_configure_global_shortcuts();
    let status = match pulse.global_shortcuts_state.status {
        GlobalShortcutsStatus::Connecting => tr!("global-shortcuts-connecting"),
        GlobalShortcutsStatus::Ready if configurable => tr!("global-shortcuts-ready"),
        GlobalShortcutsStatus::Ready => tr!("global-shortcuts-fixed"),
        GlobalShortcutsStatus::Declined => tr!("global-shortcuts-declined"),
        GlobalShortcutsStatus::Unavailable => tr!("global-shortcuts-unavailable"),
    };
    let shown = section(tr!("preferences-global-shortcuts")).description(status);
    if configurable {
        shown.content(
            button(tr!("action-configure-shortcuts"))
                .align(Align::Start, Align::Center)
                .on_press(Message::ConfigureGlobalShortcuts),
        )
    } else {
        shown
    }
}

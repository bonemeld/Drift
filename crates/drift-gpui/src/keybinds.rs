//! Shortcuts by action, as the web app names them, with its defaults; the user's own replace them in `ui.json`.

use std::collections::BTreeMap;

use gpui_kit::{Context, Entity, Keystroke, Subscription, Window};

use crate::app::Shell;
use crate::design::touch;
use crate::i18n::t;
use crate::picker::Picker;
use crate::settings::Section;
use crate::transcript::Transcript;

/// Where an action sits in the shortcut list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    General,
    Sessions,
    Messages,
    Composer,
    Session,
    Panels,
    View,
}

impl Group {
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::Sessions,
        Self::Messages,
        Self::Composer,
        Self::Session,
        Self::Panels,
        Self::View,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "drift.shortcuts.group.general",
            Self::Sessions => "drift.shortcuts.group.sessions",
            Self::Messages => "drift.shortcuts.group.messages",
            Self::Composer => "drift.shortcuts.group.composer",
            Self::Session => "drift.shortcuts.group.session",
            Self::Panels => "drift.shortcuts.group.panels",
            Self::View => "drift.shortcuts.group.view",
        }
    }
}

type Run = fn(&mut Shell, &mut Window, &mut Context<Shell>);

/// Something a shortcut does.
pub struct Keybind {
    pub action: &'static str,
    /// Its name's key in the dictionary.
    pub label: &'static str,
    pub group: Group,
    /// The shortcut it has until the user picks another.
    pub combo: Option<&'static str>,
    /// Whether it fires over a dialog.
    pub global: bool,
    /// None for what this window cannot do yet, which is not listed; its shortcut stays taken.
    pub run: Option<Run>,
}

const fn bind(group: Group, action: &'static str, label: &'static str, combo: Option<&'static str>) -> Keybind {
    Keybind {
        action,
        label,
        group,
        combo,
        global: false,
        run: None,
    }
}

impl Keybind {
    const fn global(self) -> Self {
        Self { global: true, ..self }
    }

    const fn runs(self, run: Run) -> Self {
        Self { run: Some(run), ..self }
    }
}

pub const KEYBINDS: [Keybind; 42] = [
    bind(Group::General, "palette", "command.palette", Some("ctrl+k"))
        .global()
        .runs(Shell::flip_palette),
    bind(Group::General, "settings", "drift.shortcuts.settings", Some("ctrl+,"))
        .runs(|shell, window, cx| shell.open_settings(Section::General, window, cx)),
    bind(
        Group::General,
        "showShortcuts",
        "drift.shortcuts.showShortcuts",
        Some("f1"),
    )
    .runs(|shell, window, cx| shell.open_settings(Section::Shortcuts, window, cx)),
    bind(Group::General, "newThread", "command.session.new", Some("ctrl+n")).runs(Shell::new_here),
    bind(
        Group::General,
        "searchSessions",
        "drift.search.sessions.placeholder",
        Some("ctrl+shift+f"),
    )
    .runs(Shell::toggle_search),
    bind(
        Group::General,
        "findInSession",
        "drift.shortcuts.findInSession",
        Some("ctrl+f"),
    )
    .runs(Shell::open_find),
    bind(
        Group::General,
        "focusComposer",
        "drift.shortcuts.focusComposer",
        Some("ctrl+l"),
    )
    .runs(|shell, window, cx| shell.composer.update(cx, |composer, cx| composer.focus(window, cx))),
    bind(
        Group::General,
        "focusSidebar",
        "drift.shortcuts.focusSidebar",
        Some("ctrl+shift+e"),
    )
    .runs(Shell::focus_sidebar),
    bind(
        Group::General,
        "toggleSidebar",
        "drift.shortcuts.toggleSidebar",
        Some("ctrl+b"),
    )
    .runs(|shell, window, cx| shell.toggle_sidebar(window, cx)),
    bind(
        Group::General,
        "addWorkspace",
        "drift.sidebar.addWorkspace",
        Some("ctrl+o"),
    )
    .runs(Shell::add_workspace),
    bind(
        Group::Sessions,
        "nextSession",
        "drift.shortcuts.nextSession",
        Some("ctrl+tab"),
    )
    .runs(|shell, window, cx| shell.step_session(true, window, cx)),
    bind(
        Group::Sessions,
        "previousSession",
        "drift.shortcuts.previousSession",
        Some("ctrl+shift+tab"),
    )
    .runs(|shell, window, cx| shell.step_session(false, window, cx)),
    bind(
        Group::Sessions,
        "sessionBack",
        "drift.shortcuts.sessionBack",
        Some("alt+arrowleft"),
    )
    .runs(|shell, window, cx| shell.revisit(false, window, cx)),
    bind(
        Group::Sessions,
        "sessionForward",
        "drift.shortcuts.sessionForward",
        Some("alt+arrowright"),
    )
    .runs(|shell, window, cx| shell.revisit(true, window, cx)),
    bind(
        Group::Sessions,
        "nextWorkspace",
        "drift.shortcuts.nextWorkspace",
        Some("ctrl+alt+arrowdown"),
    )
    .runs(|shell, window, cx| shell.step_workspace(true, window, cx)),
    bind(
        Group::Sessions,
        "previousWorkspace",
        "drift.shortcuts.previousWorkspace",
        Some("ctrl+alt+arrowup"),
    )
    .runs(|shell, window, cx| shell.step_workspace(false, window, cx)),
    bind(
        Group::Messages,
        "previousMessage",
        "drift.shortcuts.previousMessage",
        Some("alt+arrowup"),
    )
    .runs(|shell, _, cx| {
        shell
            .transcript
            .update(cx, |transcript, cx| transcript.walk(false, false, cx))
    }),
    bind(
        Group::Messages,
        "nextMessage",
        "drift.shortcuts.nextMessage",
        Some("alt+arrowdown"),
    )
    .runs(|shell, _, cx| {
        shell
            .transcript
            .update(cx, |transcript, cx| transcript.walk(true, false, cx))
    }),
    bind(
        Group::Messages,
        "previousPrompt",
        "drift.shortcuts.previousPrompt",
        Some("alt+shift+arrowup"),
    )
    .runs(|shell, _, cx| {
        shell
            .transcript
            .update(cx, |transcript, cx| transcript.walk(false, true, cx))
    }),
    bind(
        Group::Messages,
        "nextPrompt",
        "drift.shortcuts.nextPrompt",
        Some("alt+shift+arrowdown"),
    )
    .runs(|shell, _, cx| {
        shell
            .transcript
            .update(cx, |transcript, cx| transcript.walk(true, true, cx))
    }),
    bind(
        Group::Messages,
        "firstMessage",
        "drift.shortcuts.firstMessage",
        Some("alt+home"),
    )
    .runs(|shell, _, cx| shell.transcript.update(cx, Transcript::walk_to_first)),
    bind(
        Group::Messages,
        "lastMessage",
        "drift.shortcuts.lastMessage",
        Some("alt+end"),
    )
    .runs(|shell, _, cx| shell.transcript.update(cx, Transcript::walk_to_last)),
    bind(Group::Composer, "agentPicker", "drift.shortcuts.agentPicker", None)
        .runs(|shell, window, cx| flip(shell.agent_picker.clone(), window, cx)),
    bind(
        Group::Composer,
        "modelPicker",
        "drift.shortcuts.modelPicker",
        Some("ctrl+/"),
    )
    .runs(|shell, window, cx| flip(shell.model_picker.clone(), window, cx)),
    bind(
        Group::Composer,
        "thinkingPicker",
        "drift.shortcuts.thinkingPicker",
        Some("ctrl+."),
    )
    .runs(|shell, window, cx| flip(shell.level_picker.clone(), window, cx)),
    bind(
        Group::Composer,
        "attachFiles",
        "prompt.action.attachFile",
        Some("ctrl+u"),
    )
    .runs(Shell::pick_files),
    bind(Group::Composer, "stopTurn", "drift.shortcuts.stopTurn", None).runs(|shell, _, cx| shell.stop(cx)),
    bind(
        Group::Composer,
        "autoAccept",
        "drift.shortcuts.autoAccept",
        Some("ctrl+shift+a"),
    )
    .runs(|shell, _, cx| shell.toggle_auto_accept(cx)),
    bind(Group::Composer, "toggleUltra", "drift.shortcuts.toggleUltra", None)
        .runs(|shell, _, cx| shell.toggle_ultra(cx)),
    bind(
        Group::Session,
        "renameSession",
        "drift.shortcuts.renameSession",
        Some("f2"),
    )
    .runs(Shell::rename_in_header),
    bind(Group::Session, "archiveSession", "command.session.archive", None).runs(Shell::archive_open),
    bind(Group::Session, "forkSession", "drift.shortcuts.forkSession", None)
        .runs(|shell, window, cx| shell.fork(None, window, cx)),
    bind(
        Group::Panels,
        "toggleReview",
        "drift.shortcuts.toggleReview",
        Some("ctrl+shift+g"),
    )
    .runs(|shell, _, cx| shell.toggle_review(cx)),
    bind(
        Group::Panels,
        "toggleBrowser",
        "drift.shortcuts.toggleBrowser",
        Some("ctrl+shift+b"),
    )
    .runs(|shell, _, cx| shell.toggle_browser(cx)),
    bind(Group::Panels, "mcpServers", "dialog.mcp.title", None)
        .runs(|shell, window, cx| shell.open_settings(Section::Mcp, window, cx)),
    bind(Group::Panels, "archivedSessions", "drift.sidebar.archived", None).runs(Shell::open_archive),
    bind(Group::Panels, "cycleTheme", "command.theme.cycle", None).runs(|shell, _, cx| shell.cycle_theme(cx)),
    bind(Group::View, "zoomIn", "drift.shortcuts.zoomIn", Some("ctrl+="))
        .global()
        .runs(|shell, _, cx| shell.zoom(Some(0.1), cx)),
    bind(Group::View, "zoomOut", "drift.shortcuts.zoomOut", Some("ctrl+-"))
        .global()
        .runs(|shell, _, cx| shell.zoom(Some(-0.1), cx)),
    bind(Group::View, "zoomReset", "drift.shortcuts.zoomReset", Some("ctrl+0"))
        .global()
        .runs(|shell, _, cx| shell.zoom(None, cx)),
    bind(
        Group::View,
        "nextComputer",
        "drift.shortcuts.nextComputer",
        Some("ctrl+alt+arrowright"),
    )
    .global()
    .runs(|shell, _, cx| shell.step_computer(1, cx)),
    bind(
        Group::View,
        "previousComputer",
        "drift.shortcuts.previousComputer",
        Some("ctrl+alt+arrowleft"),
    )
    .global()
    .runs(|shell, _, cx| shell.step_computer(-1, cx)),
];

fn flip(picker: Entity<Picker>, window: &mut Window, cx: &mut Context<Shell>) {
    picker.update(cx, |picker, cx| picker.flip(window, cx));
}

/// The shortcuts the user picked, by action; none where they took one away.
pub type Overrides = BTreeMap<String, Option<String>>;

/// The combo an action has now: the user's own, which may be none, else its default.
pub fn combo_for<'a>(action: &str, overrides: &'a Overrides) -> Option<&'a str> {
    match overrides.get(action) {
        Some(chosen) => chosen.as_deref(),
        None => KEYBINDS
            .iter()
            .find(|keybind| keybind.action == action)
            .and_then(|keybind| keybind.combo),
    }
}

/// A key press as the web app writes combos: `ctrl+shift+f`, `alt+arrowup`; none for a modifier alone.
pub fn combo(keys: &Keystroke) -> Option<String> {
    let key = match keys.key.as_str() {
        "control" | "shift" | "alt" | "platform" | "function" => return None,
        "up" | "down" | "left" | "right" => format!("arrow{}", keys.key),
        "+" => "=".into(),
        other => other.to_lowercase(),
    };
    let modifiers = &keys.modifiers;
    let mut parts = Vec::with_capacity(4);
    if modifiers.control || modifiers.platform {
        parts.push("ctrl");
    }
    if modifiers.alt {
        parts.push("alt");
    }
    if modifiers.shift && key != "=" {
        parts.push("shift");
    }
    parts.push(&key);
    Some(parts.join("+"))
}

/// What a key press runs.
fn bound(keys: &Keystroke, overrides: &Overrides) -> Option<&'static Keybind> {
    let pressed = combo(keys)?;
    KEYBINDS
        .iter()
        .find(|keybind| combo_for(keybind.action, overrides) == Some(pressed.as_str()))
}

/// The digit pressed with `held`, which cannot be rebound: with Ctrl it opens the conversation at that place, with Ctrl
/// and Alt it shows the computer there.
fn digit(keys: &Keystroke, held: &str) -> Option<usize> {
    let digit = combo(keys)?.strip_prefix(held)?.parse().ok()?;
    (1..=9).contains(&digit).then_some(digit)
}

/// Gives `action` the shortcut `chosen`, or none, taking it from whatever had it.
pub fn assign(action: &str, chosen: Option<String>, overrides: &mut Overrides) {
    if let Some(chosen) = &chosen {
        let taken = KEYBINDS
            .iter()
            .filter(|keybind| keybind.action != action)
            .find(|keybind| combo_for(keybind.action, overrides) == Some(chosen.as_str()));
        if let Some(taken) = taken {
            overrides.insert(taken.action.to_string(), None);
        }
    }
    overrides.insert(action.to_string(), chosen);
}

/// A combo as people write it: `Ctrl+Shift+F`, `Alt+Up`.
pub fn written(combo: &str) -> String {
    let parts = combo.split('+').map(|part| {
        let part = part
            .strip_prefix("arrow")
            .filter(|rest| !rest.is_empty())
            .unwrap_or(part);
        let mut letters = part.chars();
        let first = letters.next().map(|first| first.to_uppercase().to_string());
        first.unwrap_or_default() + letters.as_str()
    });
    parts.collect::<Vec<_>>().join("+")
}

impl Shell {
    /// What the button of `action` says when pointed at: its words, and the shortcut it has now.
    pub fn hint(&self, words: &'static str, action: &str) -> String {
        match combo_for(action, &self.prefs.keybinds) {
            Some(combo) => format!("{} ({})", t(words), written(combo)),
            None => t(words).to_string(),
        }
    }

    /// Hears the keys pressed while nothing has the keyboard: shortcuts and paging work, and typing starts a message.
    pub fn hear_unfocused(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let (shell, here) = (cx.weak_entity(), window.window_handle());
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != here || window.focused(cx).is_some() {
                return;
            }
            let heard = shell.update(cx, |shell, cx| shell.unfocused_key(&event.keystroke, window, cx));
            if heard.unwrap_or(false) {
                cx.stop_propagation();
            }
        })
    }

    fn unfocused_key(&mut self, keys: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.run_keybind(keys, window, cx) {
            return true;
        }
        if self.modal.open.is_some() || touch() || !self.writable(cx) {
            return false;
        }
        if let "pageup" | "pagedown" = keys.key.as_str() {
            self.page(keys.key == "pageup", window, cx);
            return true;
        }
        let held = &keys.modifiers;
        let typed = keys
            .key_char
            .clone()
            .filter(|_| !(held.control || held.alt || held.platform));
        let Some(typed) = typed.filter(|typed| !typed.trim().is_empty()) else {
            return false;
        };
        self.composer.update(cx, |composer, cx| {
            composer.focus(window, cx);
            composer.insert(typed, window, cx);
        });
        true
    }

    /// Runs the shortcut a key press is bound to, when it has one here; whether it did.
    pub fn run_keybind(&mut self, keys: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let over_dialog = self.modal.open.is_some();
        if let Some(keybind) = bound(keys, &self.prefs.keybinds) {
            let run = keybind.run.filter(|_| keybind.global || !over_dialog);
            if let Some(run) = run {
                run(self, window, cx);
            }
            return run.is_some();
        }
        if let Some(place) = digit(keys, "ctrl+alt+") {
            return self.nth_computer(place, cx);
        }
        let Some(digit) = digit(keys, "ctrl+").filter(|_| !over_dialog) else {
            return false;
        };
        self.open_nth(digit, window, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(text: &'static str) -> Keystroke {
        Keystroke::parse(text).expect("a keystroke")
    }

    fn action(text: &'static str, overrides: &Overrides) -> Option<&'static str> {
        bound(&pressed(text), overrides).map(|keybind| keybind.action)
    }

    #[test]
    fn presses_find_their_actions() {
        let none = BTreeMap::new();
        assert_eq!(action("ctrl-/", &none), Some("modelPicker"));
        assert_eq!(action("ctrl-shift-f", &none), Some("searchSessions"));
        assert_eq!(action("alt-up", &none), Some("previousMessage"));
        assert_eq!(action("ctrl-=", &none), Some("zoomIn"));
        assert_eq!(action("ctrl-q", &none), None);
        assert_eq!(digit(&pressed("ctrl-9"), "ctrl+"), Some(9));
        assert_eq!(digit(&pressed("ctrl-0"), "ctrl+"), None);
        assert_eq!(digit(&pressed("ctrl-alt-2"), "ctrl+"), None);
        assert_eq!(digit(&pressed("ctrl-alt-2"), "ctrl+alt+"), Some(2));
    }

    #[test]
    fn a_shortcut_has_one_action() {
        let mut overrides = BTreeMap::new();
        assign("toggleUltra", Some("ctrl+/".into()), &mut overrides);
        assert_eq!(action("ctrl-/", &overrides), Some("toggleUltra"));
        assert_eq!(combo_for("modelPicker", &overrides), None);
        assign("toggleUltra", None, &mut overrides);
        assert_eq!(action("ctrl-/", &overrides), None);
    }

    #[test]
    fn every_action_is_named_and_no_default_is_shared() {
        for (at, keybind) in KEYBINDS.iter().enumerate() {
            assert!(crate::i18n::find(keybind.label).is_some(), "{}", keybind.label);
            let shared = KEYBINDS[..at]
                .iter()
                .any(|other| other.combo.is_some() && other.combo == keybind.combo);
            assert!(!shared, "{}", keybind.action);
        }
    }

    #[test]
    fn combos_are_written_for_people() {
        assert_eq!(written("ctrl+shift+f"), "Ctrl+Shift+F");
        assert_eq!(written("alt+arrowup"), "Alt+Up");
        assert_eq!(written("f2"), "F2");
    }
}

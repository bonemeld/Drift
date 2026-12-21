//! Shortcuts by action, as the web app names them, with its defaults; the user's own replace them in `ui.json`.

use std::collections::BTreeMap;

use gpui_kit::Keystroke;

/// An action, its default combo, and whether it fires over a dialog.
pub struct Keybind {
    pub action: &'static str,
    pub combo: Option<&'static str>,
    pub global: bool,
}

const fn bind(action: &'static str, combo: Option<&'static str>) -> Keybind {
    Keybind {
        action,
        combo,
        global: false,
    }
}

const fn global(action: &'static str, combo: &'static str) -> Keybind {
    Keybind {
        action,
        combo: Some(combo),
        global: true,
    }
}

pub const KEYBINDS: [Keybind; 42] = [
    global("palette", "ctrl+k"),
    bind("settings", Some("ctrl+,")),
    bind("showShortcuts", Some("f1")),
    bind("newThread", Some("ctrl+n")),
    bind("searchSessions", Some("ctrl+shift+f")),
    bind("findInSession", Some("ctrl+f")),
    bind("focusComposer", Some("ctrl+l")),
    bind("focusSidebar", Some("ctrl+shift+e")),
    bind("toggleSidebar", Some("ctrl+b")),
    bind("addWorkspace", Some("ctrl+o")),
    bind("nextSession", Some("ctrl+tab")),
    bind("previousSession", Some("ctrl+shift+tab")),
    bind("sessionBack", Some("alt+arrowleft")),
    bind("sessionForward", Some("alt+arrowright")),
    bind("nextWorkspace", Some("ctrl+alt+arrowdown")),
    bind("previousWorkspace", Some("ctrl+alt+arrowup")),
    bind("previousMessage", Some("alt+arrowup")),
    bind("nextMessage", Some("alt+arrowdown")),
    bind("previousPrompt", Some("alt+shift+arrowup")),
    bind("nextPrompt", Some("alt+shift+arrowdown")),
    bind("firstMessage", Some("alt+home")),
    bind("lastMessage", Some("alt+end")),
    bind("agentPicker", None),
    bind("modelPicker", Some("ctrl+/")),
    bind("thinkingPicker", Some("ctrl+.")),
    bind("attachFiles", Some("ctrl+u")),
    bind("stopTurn", None),
    bind("autoAccept", Some("ctrl+shift+a")),
    bind("toggleUltra", None),
    bind("renameSession", Some("f2")),
    bind("archiveSession", None),
    bind("forkSession", None),
    bind("toggleReview", Some("ctrl+shift+g")),
    bind("toggleBrowser", Some("ctrl+shift+b")),
    bind("mcpServers", None),
    bind("archivedSessions", None),
    bind("cycleTheme", None),
    global("zoomIn", "ctrl+="),
    global("zoomOut", "ctrl+-"),
    global("zoomReset", "ctrl+0"),
    bind("nextComputer", Some("ctrl+alt+arrowright")),
    bind("previousComputer", Some("ctrl+alt+arrowleft")),
];

/// The combo an action has now: the user's own, which may be none, else its default.
pub fn combo_for<'a>(action: &str, overrides: &'a BTreeMap<String, Option<String>>) -> Option<&'a str> {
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

/// The action a key press runs, and whether it may run over a dialog.
pub fn action_for(keys: &Keystroke, overrides: &BTreeMap<String, Option<String>>) -> Option<(&'static str, bool)> {
    let pressed = combo(keys)?;
    KEYBINDS
        .iter()
        .find(|keybind| combo_for(keybind.action, overrides) == Some(pressed.as_str()))
        .map(|keybind| (keybind.action, keybind.global))
}

impl crate::app::Shell {
    /// Runs the shortcut a key press is bound to, when it has one here; whether it did.
    pub fn run_keybind(
        &mut self,
        keys: &Keystroke,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        let Some((action, global)) = action_for(keys, &self.prefs.keybinds) else {
            return false;
        };
        if self.modal.open.is_some() && !global {
            return false;
        }
        let picker = match action {
            "agentPicker" => Some(self.agent_picker.clone()),
            "modelPicker" => Some(self.model_picker.clone()),
            "thinkingPicker" => Some(self.level_picker.clone()),
            _ => None,
        };
        if let Some(picker) = picker {
            picker.update(cx, |picker, cx| picker.flip(window, cx));
            return true;
        }
        match action {
            "toggleUltra" => self.toggle_ultra(cx),
            "focusComposer" => self.composer.update(cx, |composer, cx| composer.focus(window, cx)),
            "searchSessions" => self.toggle_search(window, cx),
            "addWorkspace" => self.add_workspace(window, cx),
            "attachFiles" => self.pick_files(window, cx),
            "stopTurn" => self.stop(cx),
            "renameSession" => self.rename_in_header(window, cx),
            "archivedSessions" => self.open_archive(window, cx),
            "settings" => self.open_settings(crate::settings::Section::Providers, window, cx),
            "toggleReview" => self.toggle_review(cx),
            "toggleBrowser" => self.toggle_browser(cx),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use gpui_kit::Keystroke;

    use super::action_for;

    fn pressed(text: &'static str) -> Keystroke {
        Keystroke::parse(text).expect("a keystroke")
    }

    #[test]
    fn presses_find_their_actions() {
        let none = BTreeMap::new();
        assert_eq!(action_for(&pressed("ctrl-/"), &none), Some(("modelPicker", false)));
        assert_eq!(
            action_for(&pressed("ctrl-shift-f"), &none),
            Some(("searchSessions", false))
        );
        assert_eq!(action_for(&pressed("alt-up"), &none), Some(("previousMessage", false)));
        assert_eq!(action_for(&pressed("ctrl-="), &none), Some(("zoomIn", true)));
        assert_eq!(action_for(&pressed("ctrl-q"), &none), None);
    }

    #[test]
    fn the_users_own_combos_replace_the_defaults() {
        let mut overrides = BTreeMap::new();
        overrides.insert("modelPicker".to_string(), None);
        overrides.insert("toggleUltra".to_string(), Some("ctrl+/".to_string()));
        assert_eq!(action_for(&pressed("ctrl-/"), &overrides), Some(("toggleUltra", false)));
    }
}

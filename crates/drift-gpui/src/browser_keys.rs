//! The window's keys as a web page's DOM names them, for the browser pane to send its page.

use gpui_kit::{Keystroke, Modifiers};

/// A key as `KeyboardEvent` describes it.
#[derive(Debug, PartialEq)]
pub struct DomKey {
    pub key: String,
    pub code: String,
    pub key_code: u32,
}

/// The DevTools Protocol's modifier bits for the keys held.
pub fn modifier_bits(modifiers: &Modifiers) -> u8 {
    u8::from(modifiers.alt)
        | (u8::from(modifiers.control) << 1)
        | (u8::from(modifiers.platform) << 2)
        | (u8::from(modifiers.shift) << 3)
}

fn named(key: &str) -> Option<(&'static str, u32)> {
    Some(match key {
        "enter" => ("Enter", 13),
        "escape" => ("Escape", 27),
        "backspace" => ("Backspace", 8),
        "tab" => ("Tab", 9),
        "delete" => ("Delete", 46),
        "insert" => ("Insert", 45),
        "home" => ("Home", 36),
        "end" => ("End", 35),
        "pageup" => ("PageUp", 33),
        "pagedown" => ("PageDown", 34),
        "left" => ("ArrowLeft", 37),
        "up" => ("ArrowUp", 38),
        "right" => ("ArrowRight", 39),
        "down" => ("ArrowDown", 40),
        _ => return None,
    })
}

fn punctuation(key: char) -> Option<(&'static str, u32)> {
    Some(match key {
        ';' => ("Semicolon", 186),
        '=' => ("Equal", 187),
        ',' => ("Comma", 188),
        '-' => ("Minus", 189),
        '.' => ("Period", 190),
        '/' => ("Slash", 191),
        '`' => ("Backquote", 192),
        '[' => ("BracketLeft", 219),
        '\\' => ("Backslash", 220),
        ']' => ("BracketRight", 221),
        '\'' => ("Quote", 222),
        _ => return None,
    })
}

/// The key as the page should see it pressed; `None` for one with no DOM name here.
pub fn dom_key(keystroke: &Keystroke) -> Option<DomKey> {
    let key = keystroke.key.as_str();
    let dom = |key: &str, code: &str, key_code: u32| DomKey {
        key: key.into(),
        code: code.into(),
        key_code,
    };
    if let Some((name, key_code)) = named(key) {
        return Some(dom(name, name, key_code));
    }
    if key == "space" {
        return Some(dom(" ", "Space", 32));
    }
    if let Some(number) = key.strip_prefix('f').and_then(|number| number.parse::<u32>().ok())
        && (1..=12).contains(&number)
    {
        let name = format!("F{number}");
        return Some(dom(&name, &name, 111 + number));
    }
    let mut chars = key.chars();
    let (Some(single), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let typed = keystroke.key_char.clone().unwrap_or_else(|| single.to_string());
    if single.is_ascii_alphabetic() {
        let upper = single.to_ascii_uppercase();
        return Some(dom(&typed, &format!("Key{upper}"), u32::from(upper)));
    }
    if single.is_ascii_digit() {
        return Some(dom(&typed, &format!("Digit{single}"), u32::from(single)));
    }
    punctuation(single).map(|(code, key_code)| dom(&typed, code, key_code))
}

/// What the key types into the page, when it types rather than commands: no Control, Alt or Windows key held,
/// and not a key with a name of its own such as Enter.
pub fn typed(keystroke: &Keystroke) -> Option<String> {
    let held = &keystroke.modifiers;
    if held.control || held.alt || held.platform || named(&keystroke.key).is_some() {
        return None;
    }
    keystroke.key_char.clone().filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use gpui_kit::Keystroke;

    use super::{DomKey, dom_key, typed};

    fn stroke(text: &str) -> Keystroke {
        Keystroke::parse_with_os(text, gpui_kit::OperatingSystem::Windows).expect("a keystroke")
    }

    #[test]
    fn a_shortcut_is_sent_as_its_key_and_not_typed() {
        let copy = stroke("ctrl-c");
        assert_eq!(
            dom_key(&copy),
            Some(DomKey {
                key: "c".into(),
                code: "KeyC".into(),
                key_code: 67
            })
        );
        assert_eq!(typed(&copy), None);
    }

    #[test]
    fn named_keys_keep_their_dom_names() {
        assert_eq!(dom_key(&stroke("enter")).map(|key| key.key), Some("Enter".into()));
        assert_eq!(dom_key(&stroke("left")).map(|key| key.key_code), Some(37));
        assert_eq!(dom_key(&stroke("f5")).map(|key| key.code), Some("F5".into()));
        assert_eq!(typed(&stroke("enter")), None);
    }
}

//! Words: every string a view shows is looked up by its key in the web app's dictionaries, `src/i18n`, in the language
//! the user chose; one a language lacks is English.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, Window};

include!(concat!(env!("OUT_DIR"), "/words.rs"));

pub struct Language {
    pub id: &'static str,
    /// The language in its own words.
    pub label: &'static str,
    /// How systems name it.
    pub tag: &'static str,
}

const fn language(id: &'static str, label: &'static str, tag: &'static str) -> Language {
    Language { id, label, tag }
}

pub const LANGUAGES: [Language; 18] = [
    language("en", "English", "en"),
    language("zh", "简体中文", "zh-CN"),
    language("zht", "繁體中文", "zh-TW"),
    language("ko", "한국어", "ko"),
    language("de", "Deutsch", "de"),
    language("es", "Español", "es"),
    language("fr", "Français", "fr"),
    language("da", "Dansk", "da"),
    language("ja", "日本語", "ja"),
    language("pl", "Polski", "pl"),
    language("ru", "Русский", "ru"),
    language("uk", "Українська", "uk"),
    language("bs", "Bosanski", "bs"),
    // Windows writes plain `ar` in the Islamic calendar.
    language("ar", "العربية", "ar-AE"),
    language("no", "Norsk", "no"),
    language("br", "Português (Brasil)", "pt-BR"),
    language("th", "ไทย", "th"),
    language("tr", "Türkçe", "tr"),
];

/// Which of `LANGUAGES` is spoken.
static SPOKEN: AtomicUsize = AtomicUsize::new(0);

/// Speaks the language `id` names from here on, English for none or one there is not.
pub fn speak(id: Option<&str>) {
    let at = LANGUAGES
        .iter()
        .position(|language| Some(language.id) == id)
        .unwrap_or(0);
    SPOKEN.store(at, Ordering::Relaxed);
    gpui_kit::component::set_locale(LANGUAGES[at].tag);
    #[cfg(target_family = "wasm")]
    crate::host::spoken(LANGUAGES[at].tag);
}

pub fn spoken() -> &'static Language {
    &LANGUAGES[SPOKEN.load(Ordering::Relaxed)]
}

/// How the system names the language times are written in; none is the user's own setting, which English leaves be.
pub fn tag() -> Option<&'static str> {
    Some(spoken()).filter(|language| language.id != "en").map(|it| it.tag)
}

/// A language's strings in the order of `EN`'s keys, empty where it has none.
fn words(at: usize) -> &'static [&'static str] {
    static WORDS: [OnceLock<Vec<&'static str>>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];
    WORDS[at].get_or_init(|| {
        let id = LANGUAGES[at].id;
        let text = OTHERS.iter().find(|(known, _)| *known == id);
        text.map_or_else(Vec::new, |(_, text)| text.split(SEPARATOR).collect())
    })
}

/// The string for a key put together at run time, such as one that names a count's plural form.
pub fn find(key: &str) -> Option<&'static str> {
    let index = EN.binary_search_by_key(&key, |(known, _)| known).ok()?;
    let own = match SPOKEN.load(Ordering::Relaxed) {
        0 => None,
        at => words(at).get(index).copied(),
    };
    Some(own.filter(|word| !word.is_empty()).unwrap_or(EN[index].1))
}

/// The string for `key`; a key the dictionary lacks shows as itself, so a missing one is seen.
pub fn t(key: &'static str) -> &'static str {
    find(key).unwrap_or(key)
}

/// The string for `key` with each `{{name}}` replaced by its value.
pub fn t_with(key: &'static str, values: &[(&str, &str)]) -> String {
    let mut text = t(key).to_string();
    for (name, value) in values {
        text = text.replace(&format!("{{{{{name}}}}}"), value);
    }
    text
}

/// Puts the text for `key` in an empty `input`, the language having changed since it was made.
pub fn reword(input: &Entity<InputState>, key: &'static str, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| input.set_placeholder(t(key), window, cx));
}

#[cfg(test)]
mod tests {
    use super::{EN, LANGUAGES, words};

    #[test]
    fn every_language_is_read_whole() {
        for (at, language) in LANGUAGES.iter().enumerate().skip(1) {
            let words = words(at);
            assert_eq!(words.len(), EN.len(), "{}", language.id);
            let said = words.iter().filter(|word| !word.is_empty()).count();
            assert!(said * 10 > EN.len() * 9, "{} says {said} of {}", language.id, EN.len());
        }
    }

    #[test]
    fn a_language_answers_the_key_english_does() {
        let german = LANGUAGES.iter().position(|language| language.id == "de").unwrap();
        let key = EN
            .binary_search_by_key(&"common.weekday.monday", |(key, _)| key)
            .unwrap();
        assert_eq!(words(german)[key], "Montag");
    }
}

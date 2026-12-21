//! Words: every string a view shows is looked up by its key in `src/i18n/en.ts`, the web app's dictionary.

include!(concat!(env!("OUT_DIR"), "/en.rs"));

/// The string for `key`; a key the dictionary lacks shows as itself, so a missing one is seen.
pub fn t(key: &'static str) -> &'static str {
    EN.binary_search_by_key(&key, |(known, _)| known)
        .map_or(key, |index| EN[index].1)
}

/// The string for a key put together at run time, such as one that names a count's plural form.
pub fn find(key: &str) -> Option<&'static str> {
    EN.binary_search_by_key(&key, |(known, _)| known)
        .ok()
        .map(|index| EN[index].1)
}

/// The string for `key` with each `{{name}}` replaced by its value.
pub fn t_with(key: &'static str, values: &[(&str, &str)]) -> String {
    let mut text = t(key).to_string();
    for (name, value) in values {
        text = text.replace(&format!("{{{{{name}}}}}"), value);
    }
    text
}

//! Turns the web app's dictionaries (`src/i18n`) into the tables the window looks strings up in, so both apps say the
//! same words from the same files.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

fn main() {
    details();
    words();
}

/// The exe's icon, name and version, and the page it serves to browsers.
fn details() {
    if std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|family| family != "wasm") {
        println!("cargo:rerun-if-changed=web");
    }
    const ICON: &str = "../../src-tauri/icons/icon.ico";
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set("ProductName", "Drift")
            .set("FileDescription", "Drift")
            .compile()
            .expect("the exe's details compile");
    }
}

/// Between one string of a language and the next.
const SEPARATOR: char = '\u{1}';

fn words() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/i18n");
    println!("cargo:rerun-if-changed={}", folder.display());
    let out = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let english = dictionary(&folder.join("en.ts"));

    let mut table = format!("const SEPARATOR: char = {SEPARATOR:?};\nstatic EN: &[(&str, &str)] = &[\n");
    for (key, value) in &english {
        writeln!(table, "    ({key:?}, {value:?}),").expect("a string takes the line");
    }
    table.push_str("];\nstatic OTHERS: &[(&str, &str)] = &[\n");
    let files = std::fs::read_dir(&folder).expect("src/i18n is read");
    for file in files.map(|file| file.expect("src/i18n is read").path()) {
        let id = file
            .file_stem()
            .and_then(|name| name.to_str())
            .expect("a language's name");
        if id == "en" {
            continue;
        }
        // Its strings alone, in the order of the English keys, so the keys are held once.
        let said = dictionary(&file);
        let strings: Vec<&str> = english
            .keys()
            .map(|key| said.get(key).map_or("", String::as_str))
            .collect();
        let path = Path::new(&out).join(format!("{id}.txt"));
        std::fs::write(&path, strings.join(&SEPARATOR.to_string())).expect("a language is written");
        writeln!(table, "    ({id:?}, include_str!({path:?})),").expect("a string takes the line");
    }
    table.push_str("];\n");
    std::fs::write(Path::new(&out).join("words.rs"), table).expect("the table is written");
}

/// The strings of one language by key.
fn dictionary(file: &Path) -> BTreeMap<String, String> {
    println!("cargo:rerun-if-changed={}", file.display());
    let text = std::fs::read_to_string(file).expect("a language is read");
    let mut strings = strings(&text).into_iter();
    let mut pairs = BTreeMap::new();
    while let (Some(key), Some(value)) = (strings.next(), strings.next()) {
        // A string this reader pairs wrongly would shift every key after it onto a value.
        let named = key.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        assert!(named, "{}: {key:?} is read as a key", file.display());
        pairs.entry(key).or_insert(value);
    }
    pairs
}

/// Every quoted string of the file in order, escapes undone: keys and values alternate.
fn strings(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut chars = text.chars();
    while let Some(next) = chars.next() {
        if next == '/' && chars.clone().next() == Some('/') {
            chars.find(|&c| c == '\n');
        } else if next == '"' || next == '\'' {
            found.push(string(&mut chars, next));
        }
    }
    found
}

/// The rest of one string up to its closing `quote`, the opening one already taken.
fn string(chars: &mut std::str::Chars<'_>, quote: char) -> String {
    let mut value = String::new();
    while let Some(next) = chars.next() {
        match next {
            end if end == quote => break,
            '\\' => match chars.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some('u') => {
                    let code: String = chars.take(4).collect();
                    let unit = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32);
                    value.push(unit.unwrap_or('\u{fffd}'));
                }
                Some(other) => value.push(other),
                None => break,
            },
            other => value.push(other),
        }
    }
    value
}

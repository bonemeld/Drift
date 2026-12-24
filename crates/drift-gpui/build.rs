//! Turns the web app's English dictionary (`src/i18n/en.ts`) into a sorted table the window looks strings up in,
//! so both apps say the same words from one file.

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

fn words() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/i18n/en.ts");
    println!("cargo:rerun-if-changed={}", source.display());
    let text = std::fs::read_to_string(&source).expect("src/i18n/en.ts is read");

    let mut strings = strings(&text).into_iter();
    let mut pairs = Vec::new();
    while let (Some(key), Some(value)) = (strings.next(), strings.next()) {
        // A string this reader pairs wrongly would shift every key after it onto a value.
        let named = key.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        assert!(named, "src/i18n/en.ts: {key:?} is read as a key");
        pairs.push((key, value));
    }
    pairs.sort();
    pairs.dedup_by(|later, earlier| later.0 == earlier.0);

    let mut table = String::from("static EN: &[(&str, &str)] = &[\n");
    for (key, value) in pairs {
        writeln!(table, "    ({key:?}, {value:?}),").expect("a string takes the line");
    }
    table.push_str("];\n");
    let out = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("en.rs");
    std::fs::write(out, table).expect("the table is written");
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

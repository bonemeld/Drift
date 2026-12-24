//! The fonts of scripts few conversations have: each is fetched from whoever served the page the first time one of its
//! characters is shown.

use std::borrow::Cow;
use std::collections::HashSet;

use gpui_kit::App;
use http::Method;

use super::transport;

/// Each block of characters with no glyph in the fonts the page comes with, and the file in `fonts/scripts` that has it.
const SCRIPTS: [(u32, u32, &str); 30] = [
    (0x0530, 0x058f, "armenian"),
    (0x0590, 0x05ff, "hebrew"),
    (0x0600, 0x06ff, "arabic"),
    (0x0750, 0x077f, "arabic"),
    (0x08a0, 0x08ff, "arabic"),
    (0x0900, 0x097f, "devanagari"),
    (0x0980, 0x09ff, "bengali"),
    (0x0a00, 0x0a7f, "gurmukhi"),
    (0x0a80, 0x0aff, "gujarati"),
    (0x0b80, 0x0bff, "tamil"),
    (0x0c00, 0x0c7f, "telugu"),
    (0x0c80, 0x0cff, "kannada"),
    (0x0d00, 0x0d7f, "malayalam"),
    (0x0d80, 0x0dff, "sinhala"),
    (0x0e00, 0x0e7f, "thai"),
    (0x0e80, 0x0eff, "lao"),
    (0x1000, 0x109f, "myanmar"),
    (0x10a0, 0x10ff, "georgian"),
    (0x1200, 0x139f, "ethiopic"),
    (0x1780, 0x17ff, "khmer"),
    (0x19e0, 0x19ff, "khmer"),
    (0x1c90, 0x1cbf, "georgian"),
    (0x1cd0, 0x1cff, "devanagari"),
    (0x2d00, 0x2d2f, "georgian"),
    (0x2d80, 0x2ddf, "ethiopic"),
    (0xa8e0, 0xa8ff, "devanagari"),
    (0xfb13, 0xfb17, "armenian"),
    (0xfb1d, 0xfb4f, "hebrew"),
    (0xfb50, 0xfdff, "arabic"),
    (0xfe70, 0xfeff, "arabic"),
];

fn script(text: &str) -> Option<&'static str> {
    text.chars().find_map(|letter| {
        let code = u32::from(letter);
        SCRIPTS
            .iter()
            .find(|(first, last, _)| (*first..=*last).contains(&code))
            .map(|(.., script)| *script)
    })
}

/// Fetches the font of each script as its first character is shown.
pub fn follow(cx: &App) {
    let mut asked = HashSet::new();
    cx.on_missing_glyphs(move |missing, cx| {
        let wanted: Vec<_> = missing.iter().filter_map(|glyph| script(glyph.grapheme())).collect();
        for script in wanted {
            if asked.insert(script) {
                fetch(script, cx);
            }
        }
    })
    .detach();
}

fn fetch(script: &'static str, cx: &App) {
    cx.spawn(async move |cx| {
        // The browser keeps a file for good, so a new version asks for it by another address.
        let path = format!("/assets/fonts/{script}.ttf?{}", super::VERSION);
        let font = match transport::fetch(&Method::GET, &path, None).await {
            Ok(answer) if answer.status == 200 => answer.body,
            _ => return eprintln!("drift: no {script} font"),
        };
        cx.update(|cx| {
            if let Err(error) = cx.text_system().add_fonts(vec![Cow::Owned(font)]) {
                eprintln!("drift: {script} font not loaded: {error}");
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

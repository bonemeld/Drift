//! A double click on a path anywhere copies the whole of it, written with this platform's separators.

use std::ops::Range;

use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::{
    App, Bounds, ClipboardItem, ElementId, Entity, Global, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, Pixels, RenderOnce, SharedString, TextLayout, Window, div,
};

/// The path copied last, for the window to say.
pub struct Copied(pub String);

impl Global for Copied {}

/// What a path cannot contain: whitespace, quotes, brackets and the like end it.
fn ends_path(letter: char) -> bool {
    letter.is_whitespace() || "\"'`<>|()[]{},;*?".contains(letter)
}

fn has_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/')
}

/// Starts as only a path does: `C:\`, `/`, `~/`, `./` or `../`.
fn is_rooted(text: &str) -> bool {
    let rest = ["..", ".", "~"]
        .iter()
        .find_map(|start| text.strip_prefix(start))
        .unwrap_or(text);
    has_drive(text) || rest.starts_with(['/', '\\'])
}

fn separators(text: &str) -> usize {
    text.matches(['/', '\\']).count()
}

fn could_be_path(text: &str) -> bool {
    separators(text) > 0 && text.contains(|letter: char| letter.is_ascii_alphabetic()) && !text.contains("://")
}

/// Text without the `:line` or `:line:column` after a path.
fn without_line(text: &str) -> &str {
    let once = |text: &str| -> Option<usize> {
        let (before, digits) = text.rsplit_once(':')?;
        (!digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit())).then_some(before.len())
    };
    let first = once(text).map_or(text, |end| &text[..end]);
    once(first).map_or(first, |end| &first[..end])
}

/// Where in `text` the path around byte `at` is; none when what is there is not one.
pub fn path_at(text: &str, at: usize) -> Option<Range<usize>> {
    let at = text.floor_char_boundary(at);
    let before = text[..at].char_indices().rev().find(|(_, letter)| ends_path(*letter));
    let mut start = before.map_or(0, |(at, letter)| at + letter.len_utf8());
    let end = text[at..].find(ends_path).map_or(text.len(), |past| at + past);
    // A mention names the path after its sign, and punctuation after a path belongs to the sentence.
    start += usize::from(text[start..end].starts_with('@'));
    let path = without_line(text[start..end].trim_end_matches(['.', ',', ':', ';', '!']));
    if !could_be_path(path) {
        return None;
    }
    // `a/b` alone is too often prose ("and/or"); a file name or a longer chain is a path.
    let extension = path.rsplit_once('.').is_some_and(|(_, extension)| {
        (1..=8).contains(&extension.len()) && extension.bytes().all(|letter| letter.is_ascii_alphanumeric())
    });
    (is_rooted(path) || extension || separators(path) > 1).then(|| start..start + path.len())
}

/// The whole of `text` as one path, spaces and all, as code in a sentence holds it; none when it is not one.
pub fn whole(text: &str) -> Option<&str> {
    let text = text.trim();
    let path = without_line(text.strip_prefix('@').unwrap_or(text));
    if path.contains(|letter: char| "\n\t\"'`<>|".contains(letter)) || !could_be_path(path) {
        return None;
    }
    // With spaces it must start as a path does; a command with a path in it is not one.
    (!path.contains(char::is_whitespace) || is_rooted(path)).then_some(path)
}

/// `path` as this platform writes it: `/c/Users` is `C:\Users` on Windows.
fn native(path: &str, windows: bool) -> String {
    if !windows {
        return path.replace('\\', "/");
    }
    let mut letters = path.strip_prefix('/').unwrap_or_default().chars();
    let drive = letters.next().filter(char::is_ascii_alphabetic);
    let path = match (drive, letters.next()) {
        (Some(drive), None | Some('/')) => format!("{}:/{}", drive.to_ascii_uppercase(), letters.as_str()),
        _ => path.to_string(),
    };
    path.replace('/', "\\")
}

pub fn copy(path: &str, cx: &mut App) {
    let path = native(path, cfg!(windows));
    cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
    cx.set_global(Copied(path));
}

/// Hears a double click on a path in text already laid out in `bounds`.
pub fn hear(layout: &TextLayout, bounds: Bounds<Pixels>, window: &mut Window) {
    let layout = layout.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
        let double = event.button == MouseButton::Left && event.click_count == 2;
        if !double || !phase.bubble() || !bounds.contains(&event.position) {
            return;
        }
        let Ok(at) = layout.index_for_position(event.position) else {
            return;
        };
        let text = layout.text();
        if let Some(found) = path_at(&text, at) {
            copy(&text[found], cx);
        }
    });
}

/// The path at byte `at` of Markdown `source`: a whole span of code, else the one in its line.
fn in_markdown(source: &str, at: usize) -> Option<&str> {
    let at = source.floor_char_boundary(at);
    let start = source[..at].rfind('\n').map_or(0, |line| line + 1);
    let line = source[start..].lines().next().unwrap_or_default();
    let at = (at - start).min(line.len());
    let (before, after) = line.split_at(at);
    let code = (before.matches('`').count() % 2 == 1).then(|| {
        let from = before.rfind('`').map_or(0, |tick| tick + 1);
        let to = after.find('`').map_or(line.len(), |tick| at + tick);
        &line[from..to]
    });
    code.and_then(whole)
        .or_else(|| path_at(line, at).map(|found| &line[found]))
}

/// Markdown whose paths a double click copies. `dress` styles the view.
#[derive(IntoElement)]
pub struct Words {
    id: SharedString,
    text: String,
    state: Option<Entity<TextViewState>>,
    dress: Box<dyn FnOnce(TextView) -> TextView>,
}

impl Words {
    /// `state` is the view's own where something else keeps it.
    pub fn new(
        id: impl Into<SharedString>,
        text: String,
        state: Option<Entity<TextViewState>>,
        dress: impl FnOnce(TextView) -> TextView + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            text,
            state,
            dress: Box::new(dress),
        }
    }
}

impl RenderOnce for Words {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = self.text;
        let state = self.state.unwrap_or_else(|| {
            let id = ElementId::Name(format!("{}/words", self.id).into());
            let state = window.use_keyed_state(id, cx, |_, cx| TextViewState::markdown(&text, cx).hit_testable(true));
            state.update(cx, |state, cx| state.set_text(&text, cx));
            state
        });
        let view = (self.dress)(TextView::new(&state));
        div()
            .capture_any_mouse_down(move |event, _, cx| {
                if event.button != MouseButton::Left || event.click_count != 2 {
                    return;
                }
                let state = state.read(cx);
                let Some(hit) = state.source_offset_for_point(event.position) else {
                    return;
                };
                let words = state.rendered_text();
                let (source, at) = crate::prose::plain(words.source(), hit.offset());
                if let Some(path) = in_markdown(&source, at).map(str::to_string) {
                    copy(&path, cx);
                }
            })
            .child(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The path found at the `|` in `marked`.
    fn clicked(marked: &str) -> Option<String> {
        let at = marked.find('|')?;
        let text = marked.replace('|', "");
        path_at(&text, at).map(|found| text[found].to_string())
    }

    #[test]
    fn a_path_is_found_whole_without_the_sentence_around_it() {
        let found = |marked: &str| clicked(marked).unwrap_or_default();
        assert_eq!(
            found("see C:/Users/Kyle/Desk|top/C++/Drift/src/app.tsx for it"),
            "C:/Users/Kyle/Desktop/C++/Drift/src/app.tsx"
        );
        assert_eq!(found("edit `src/ui/mark|down.tsx`."), "src/ui/markdown.tsx");
        assert_eq!(found("(at crates/engine/src/l|ib.rs:47)"), "crates/engine/src/lib.rs");
        assert_eq!(
            found("log in /c/Users/Lo|cal/Temp/x.log, then"),
            "/c/Users/Local/Temp/x.log"
        );
        assert_eq!(found("~/.config/dr|ift/drift.json"), "~/.config/drift/drift.json");
        assert_eq!(found("a folder: docs/rese|arch/"), "docs/research/");
        assert_eq!(found("look at @src/ui/compo|ser.tsx"), "src/ui/composer.tsx");
    }

    #[test]
    fn prose_numbers_and_addresses_are_not_paths() {
        for text in [
            "and/|or",
            "on 2026/10|/15",
            "open https://github.com/a|b/c",
            "just a wo|rd",
            "é/|é",
        ] {
            assert_eq!(clicked(text), None, "{text}");
        }
    }

    #[test]
    fn code_keeps_the_spaces_of_a_path_but_not_of_a_command() {
        let program = r"C:\Program Files\Git\bin\bash.exe";
        assert_eq!(whole(program), Some(program));
        assert_eq!(whole(" src/ui/app.tsx:40 "), Some("src/ui/app.tsx"));
        assert_eq!(whole("src/ui"), Some("src/ui"));
        assert_eq!(whole("git checkout -- src/ui/app.tsx"), None);
        let source = "first\nrun `C:/Program Files/Git/git.exe` now";
        assert_eq!(in_markdown(source, 20), Some("C:/Program Files/Git/git.exe"));
    }

    #[test]
    fn a_path_is_written_as_the_platform_does() {
        assert_eq!(native("C:/Users/Kyle/app.tsx", true), r"C:\Users\Kyle\app.tsx");
        assert_eq!(native("/c/Users/Kyle", true), r"C:\Users\Kyle");
        assert_eq!(native("/home/kyle", true), r"\home\kyle");
        assert_eq!(native(r"src\ui\app.tsx", false), "src/ui/app.tsx");
    }
}

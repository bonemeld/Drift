//! Typing `@` in the composer searches the workspace's files; the chosen path goes into the draft, and the file
//! goes with the prompt for the model to read.

use std::time::Duration;

use drift_types::session::Part;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, prelude::FluentBuilder as _,
};

use crate::app::Shell;
use crate::design::{color, corner_px, motion, px, slim, text_px, type_};
use crate::drafts::Sent;

/// The most paths the list offers at once.
const MAX_HITS: usize = 8;
/// Typing waits this long for a pause, so the engine searches once rather than once a letter.
const SEARCH_DELAY: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct MentionState {
    /// What follows the `@` at the caret, while one is being typed.
    query: Option<String>,
    hits: Vec<String>,
    cursor: usize,
    list: ScrollHandle,
    /// The search for what is typed now; a newer one drops it.
    search: Option<Task<()>>,
    /// The paths chosen for this draft; those still in its text go with it.
    pub chosen: Vec<String>,
}

impl MentionState {
    pub fn open(&self) -> bool {
        self.query.is_some() && !self.hits.is_empty()
    }
}

/// The `@path` being typed just before `caret`, as the byte where its `@` is and the path so far.
fn typed_at(text: &str, caret: usize) -> Option<(usize, &str)> {
    let before = text.get(..caret)?;
    let at = before.rfind('@')?;
    let path = &before[at + 1..];
    let starts_word = before[..at].chars().next_back().is_none_or(char::is_whitespace);
    let pathlike = path
        .chars()
        .all(|character| character.is_alphanumeric() || "_./\\-".contains(character));
    (starts_word && pathlike).then_some((at, path))
}

impl Shell {
    /// Looks again at what is typed before the caret: a mention being typed searches, anything else closes the list.
    pub fn mention_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, caret) = {
            let composer = self.composer.read(cx);
            (composer.value().to_string(), composer.cursor())
        };
        let query = typed_at(&text, caret).map(|(_, path)| path.to_string());
        if query == self.mention.query {
            return;
        }
        self.mention.query = query.clone();
        let (Some(query), Some(workspace)) = (query, self.selected_workspace.clone()) else {
            self.mention.search = None;
            self.mention.hits.clear();
            return cx.notify();
        };
        let client = self.client.clone();
        self.mention.search = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            let found = client
                .find_files(&workspace, &query, MAX_HITS)
                .await
                .unwrap_or_default();
            this.update(cx, |this, cx| {
                this.mention.hits = found.into_iter().map(|hit| hit.replace('\\', "/")).collect();
                this.mention.cursor = 0;
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn mention_step(&mut self, by: isize, cx: &mut Context<Self>) {
        let last = self.mention.hits.len().saturating_sub(1);
        self.mention.cursor = self.mention.cursor.saturating_add_signed(by).min(last);
        self.mention.list.scroll_to_item(self.mention.cursor);
        cx.notify();
    }

    pub fn mention_dismiss(&mut self, cx: &mut Context<Self>) {
        self.mention.hits.clear();
        self.mention.search = None;
        cx.notify();
    }

    /// Enter or Tab with the list up: puts the highlighted path in. `false` when the list is not up.
    pub fn mention_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(path) = self
            .mention
            .open()
            .then(|| self.mention.hits.get(self.mention.cursor).cloned())
            .flatten()
        else {
            return false;
        };
        self.mention_pick(path, window, cx);
        true
    }

    /// Replaces the `@…` at the caret with `@path ` and puts the caret after it.
    fn mention_pick(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let (text, caret) = {
            let composer = self.composer.read(cx);
            (composer.value().to_string(), composer.cursor())
        };
        let Some((at, _)) = typed_at(&text, caret) else {
            return;
        };
        let draft = format!("{}@{path} {}", &text[..at], &text[caret..]);
        let after = at + path.len() + 2;
        if !self.mention.chosen.contains(&path) {
            self.mention.chosen.push(path);
        }
        self.mention.query = None;
        self.mention_dismiss(cx);
        self.set_draft(&draft, Some(after), window, cx);
    }

    /// The files mentioned in `text` that were chosen from the list, as parts the engine reads them from.
    pub fn mention_parts(&self, Sent { text, mentions }: &Sent) -> Vec<Part> {
        let Some(root) = self
            .selected_workspace
            .as_ref()
            .and_then(|id| self.workspaces.iter().find(|entry| entry.info.id == *id))
            .map(|entry| entry.info.path.replace('\\', "/"))
        else {
            return Vec::new();
        };
        let root = root.trim_end_matches('/');
        mentions
            .iter()
            .filter(|path| mentioned(text, path))
            .map(|path| Part::File {
                mime: "text/plain".into(),
                name: path.rsplit('/').next().unwrap_or(path).into(),
                url: format!("file:///{}", encoded(&format!("{root}/{path}"))),
                path: None,
                image: None,
                media: None,
            })
            .collect()
    }
}

/// Whether `@path` stands in `text` as a whole mention: `@src/db` is not inside `@src/db.ts`, though a
/// sentence may end right after one.
fn mentioned(text: &str, path: &str) -> bool {
    let mention = format!("@{path}");
    text.match_indices(&mention).any(|(at, _)| {
        let rest = &text[at + mention.len()..];
        let mut after = rest.chars();
        match after.next() {
            None => true,
            Some('.') => after.next().is_none_or(char::is_whitespace),
            Some(next) => next.is_whitespace() || ",;:!?)]}\"'`".contains(next),
        }
    })
}

/// A path as a `file:` URL writes it: what is not plainly safe, percent-encoded byte by byte.
pub fn encoded(path: &str) -> String {
    path.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// The list of paths over the composer.
pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let rows = shell.mention.hits.iter().enumerate().map(|(index, path)| {
        let at_cursor = index == shell.mention.cursor;
        let picked = path.clone();
        div()
            .id(("mention-row", index))
            .mx(px(4.))
            .px(px(9.))
            .py(px(6.))
            .rounded(corner_px(6.))
            .truncate()
            .cursor_pointer()
            .font_family(type_::code_font())
            .text_size(text_px(12.))
            .text_color(match at_cursor {
                true => color::ink(),
                false => color::ink_muted(),
            })
            .when(at_cursor, |row| row.bg(color::selected()))
            .on_mouse_move(cx.listener(move |shell, _, _, cx| {
                if shell.mention.cursor != index {
                    shell.mention.cursor = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |shell, _, window, cx| shell.mention_pick(picked.clone(), window, cx)))
            .child(path.clone())
    });
    let panel = div()
        .w(px(if slim() { 340. } else { 560. }))
        .rounded(corner_px(10.))
        .border_1()
        .border_color(color::edge_strong())
        .bg(color::overlay())
        .shadow_lg()
        .overflow_hidden()
        .child(
            div()
                .id("mention-list")
                .max_h(px(320.))
                .overflow_y_scroll()
                .track_scroll(&shell.mention.list)
                .py(px(4.))
                .children(rows),
        );
    motion::rise_in(panel, "mention-menu", motion::POP).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{encoded, mentioned, typed_at};

    #[test]
    fn a_mention_is_typed_at_the_start_of_a_word() {
        assert_eq!(typed_at("look at @src/ma", 15), Some((8, "src/ma")));
        assert_eq!(typed_at("@", 1), Some((0, "")));
        assert_eq!(typed_at("mail me@home", 12), None);
        assert_eq!(typed_at("@src/a b", 8), None);
    }

    #[test]
    fn only_whole_mentions_count() {
        assert!(mentioned("see @src/db.ts.", "src/db.ts"));
        assert!(mentioned("(@a.rs)", "a.rs"));
        assert!(!mentioned("see @src/db.ts", "src/db"));
    }

    #[test]
    fn paths_are_written_as_urls() {
        assert_eq!(encoded("C:/my notes/a#1.md"), "C:/my%20notes/a%231.md");
    }
}

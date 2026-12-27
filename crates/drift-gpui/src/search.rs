//! The sidebar's one search box: titles and what was said, across every workspace, answered by the engine a
//! moment after typing stops. Results stand in for the workspace list; Up, Down, Enter and Escape drive them.

use std::cell::RefCell;
use std::ops::Range;
use std::time::Duration;

use drift_types::workspace::SearchHit;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, HighlightStyle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, StyledText, Subscription, Task,
    Window, div, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{Cut as _, color, corner_px, icon_px, px, text_px};
use crate::i18n::{reword, t};
use crate::spot::Sought;

/// Keystrokes settle before the engine is asked.
const SETTLE: Duration = Duration::from_millis(180);
const MIN_CHARS: usize = 2;

pub struct Search {
    pub open: bool,
    input: Entity<InputState>,
    /// What the hits answer.
    query: String,
    hits: Vec<SearchHit>,
    active: usize,
    searching: bool,
    /// The pending ask; a newer one drops it.
    asking: Option<Task<()>>,
}

impl Search {
    pub fn reword(&self, window: &mut Window, cx: &mut Context<Shell>) {
        reword(&self.input, "drift.search.sessions.placeholder", window, cx);
    }

    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> (Self, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("drift.search.sessions.placeholder")));
        let typing = cx.subscribe_in(
            &input,
            window,
            |shell, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().trim().to_string();
                    shell.search_for(query, cx);
                }
                InputEvent::PressEnter { .. } => shell.open_hit(None, window, cx),
                _ => {}
            },
        );
        let search = Self {
            open: false,
            input,
            query: String::new(),
            hits: Vec::new(),
            active: 0,
            searching: false,
            asking: None,
        };
        (search, typing)
    }

    /// The results take the sidebar's list while there is enough typed to search for.
    pub fn showing(&self) -> bool {
        self.open && self.query.chars().count() >= MIN_CHARS
    }
}

impl Shell {
    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.open = !self.search.open;
        if self.search.open {
            self.search.input.update(cx, |input, cx| input.focus(window, cx));
        } else {
            self.close_search(window, cx);
        }
        cx.notify();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.open = false;
        self.search.asking = None;
        self.search.query.clear();
        self.search.hits.clear();
        self.search
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.rest(window, cx);
        cx.notify();
    }

    fn search_for(&mut self, query: String, cx: &mut Context<Self>) {
        self.search.query = query.clone();
        if query.chars().count() < MIN_CHARS {
            self.search.asking = None;
            self.search.hits.clear();
            self.search.searching = false;
            return cx.notify();
        }
        self.search.searching = true;
        let client = self.client.clone();
        self.search.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let found = client.search(&query).await;
            this.update(cx, |this, cx| {
                this.search.searching = false;
                match found {
                    Ok(hits) => {
                        this.search.hits = hits;
                        this.search.active = 0;
                    }
                    Err(error) => this.fail(&error, cx),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    #[cfg(feature = "snapshot")]
    pub fn stage_search(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .input
            .update(cx, |input, cx| input.set_value(query, window, cx));
        self.search_for(query.to_string(), cx);
    }

    fn step_search(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.search.hits.len();
        if count > 0 {
            self.search.active = (self.search.active as isize + by).rem_euclid(count as isize) as usize;
            cx.notify();
        }
    }

    /// Opens a hit, the active one when `None`; a match in the text opens at the message it is in.
    fn open_hit(&mut self, at: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hit) = self.search.hits.get(at.unwrap_or(self.search.active)).cloned() else {
            return;
        };
        let query = self.search.query.clone();
        self.selected_workspace = Some(hit.workspace_id);
        self.open(Some(hit.session_id), window, cx);
        if let Some(message) = hit.message_id {
            self.transcript
                .update(cx, |transcript, cx| transcript.seek_message(message.clone(), cx));
            self.find_from(&query, message, window, cx);
        }
    }
}

/// Whether `text` at `from` starts with `needle`, already in lower case; where that match ends.
fn match_at(text: &str, from: usize, needle: &str) -> Option<usize> {
    let mut rest = needle;
    for (at, character) in text[from..].char_indices() {
        if rest.is_empty() {
            return Some(from + at);
        }
        for lower in character.to_lowercase() {
            rest = rest.strip_prefix(lower)?;
        }
    }
    rest.is_empty().then_some(text.len())
}

/// Each place `query` is in `text`, ignoring case, as byte ranges of `text`.
fn each_match(text: &str, query: &str) -> impl Iterator<Item = Range<usize>> {
    let needle = query.to_lowercase();
    // The bytes a match can start with: an ASCII letter in either case, or the lead byte of anything else.
    let first = needle.bytes().next();
    let mut from = 0;
    std::iter::from_fn(move || {
        let first = first?;
        while from < text.len() {
            let start = from;
            let byte = text.as_bytes()[start];
            from += 1;
            if (byte.to_ascii_lowercase() == first || !byte.is_ascii())
                && text.is_char_boundary(start)
                && let Some(end) = match_at(text, start, &needle)
            {
                from = end;
                return Some(start..end);
            }
        }
        None
    })
}

pub fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    each_match(text, query).collect()
}

pub fn holds(text: &str, query: &str) -> bool {
    each_match(text, query).next().is_some()
}

thread_local! {
    static SOUGHT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Marks `words` wherever tools' output, commands and diffs are drawn, until told otherwise.
pub fn seek(words: &str) {
    SOUGHT.with(|sought| sought.replace(words.to_string()));
}

/// The words being sought in `text`, marked.
pub fn marks(text: &str) -> Vec<(Range<usize>, HighlightStyle)> {
    let mark = HighlightStyle {
        background_color: Some(color::mark(false)),
        ..Default::default()
    };
    SOUGHT.with_borrow(|sought| each_match(text, sought).map(|range| (range, mark)).collect())
}

/// `text` with the words being sought in it marked.
pub fn marked(text: String) -> Sought {
    let marks = marks(&text);
    let first = marks.first().map(|(range, _)| range.start);
    Sought::new(StyledText::new(text).with_highlights(marks), first)
}

/// [`marked`] text that the pointer can select.
pub fn selectable(id: impl Into<gpui_kit::ElementId>, text: String) -> Sought {
    let said = SharedString::from(text.clone());
    marked(text).selectable(id, said)
}

/// `text` with every match marked, the one at `active` apart from the others.
pub fn highlighted(text: &str, query: &str, active: Option<usize>) -> StyledText {
    let mark = |nth| HighlightStyle {
        background_color: Some(color::mark(active == Some(nth))),
        color: Some(color::ink()),
        ..Default::default()
    };
    let ranges: Vec<_> = each_match(text, query)
        .enumerate()
        .map(|(nth, range)| (range, mark(nth)))
        .collect();
    StyledText::new(text.to_string()).with_highlights(ranges)
}

/// The search box under the sidebar's top bar.
pub fn field(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if !shell.search.open {
        return None;
    }
    let clear = (!shell.search.query.is_empty()).then(|| {
        crate::design::control::hinted(
            div()
                .id("search-clear")
                .flex()
                .items_center()
                .justify_center()
                .size(px(20.))
                .rounded(corner_px(4.))
                .cursor_pointer()
                .hover(|button| button.bg(color::hover()))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.search.input.update(cx, |input, cx| {
                        input.set_value("", window, cx);
                        input.focus(window, cx);
                    });
                    shell.search_for(String::new(), cx);
                }))
                .child(
                    svg()
                        .path("icons/x.svg")
                        .size(icon_px(12.))
                        .text_color(color::ink_faint()),
                ),
            t("drift.search.clear"),
        )
    });
    let row = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .mx(px(8.))
        .mb(px(6.))
        .pl(px(8.))
        .pr(px(4.))
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::edge())
        .bg(color::raised().opacity(0.45))
        .text_size(text_px(13.))
        .capture_action(cx.listener(|shell, _: &MoveUp, _, cx| {
            cx.stop_propagation();
            shell.step_search(-1, cx);
        }))
        .capture_action(cx.listener(|shell, _: &MoveDown, _, cx| {
            cx.stop_propagation();
            shell.step_search(1, cx);
        }))
        .capture_action(cx.listener(|shell, _: &Escape, window, cx| {
            cx.stop_propagation();
            shell.close_search(window, cx);
        }))
        .child(
            svg()
                .path("icons/search.svg")
                .size(icon_px(14.))
                .text_color(color::ink_faint()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(&shell.search.input).appearance(false)),
        )
        .children(clear);
    Some(row.into_any_element())
}

/// The results, in place of the workspaces while a search is under way.
pub fn results(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let search = &shell.search;
    let quiet = |text: &str| {
        div()
            .px(px(8.))
            .py(px(12.))
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(text.to_string())
            .into_any_element()
    };
    if search.hits.is_empty() {
        let said = if search.searching {
            t("common.loading")
        } else {
            t("drift.search.empty")
        };
        return vec![quiet(said)];
    }
    search
        .hits
        .iter()
        .enumerate()
        .map(|(at, hit)| hit_row(shell, hit, at, cx))
        .collect()
}

fn hit_row(shell: &Shell, hit: &SearchHit, at: usize, cx: &mut Context<Shell>) -> AnyElement {
    let query = &shell.search.query;
    let workspace = shell
        .workspaces
        .iter()
        .find(|entry| entry.info.id == hit.workspace_id)
        .map_or_else(String::new, |entry| entry.info.name.clone());
    let title = match hit.title.as_str() {
        "" => t("drift.thread.untitled").to_string(),
        title => title.to_string(),
    };
    let archived = hit.archived.then(|| {
        div()
            .flex_shrink_0()
            .rounded_full()
            .border_1()
            .border_color(color::edge())
            .px(px(6.))
            .text_size(text_px(10.))
            .text_color(color::ink_faint())
            .child(t("drift.search.archived"))
    });
    let excerpt = hit.excerpt.as_ref().map(|excerpt| {
        div()
            .mt(px(2.))
            .text_size(text_px(11.))
            .line_height(text_px(15.))
            .text_color(color::ink_muted())
            .line_clamp(2)
            .child(highlighted(excerpt, query, None))
    });
    div()
        .id(SharedString::from(format!("hit-{at}")))
        .w_full()
        .rounded(corner_px(6.))
        .px(px(8.))
        .py(px(6.))
        .cursor_pointer()
        .when(shell.search.active == at, |row| row.bg(color::selected()))
        .hover(|row| row.bg(color::hover()))
        .on_click(cx.listener(move |shell, _, window, cx| shell.open_hit(Some(at), window, cx)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(text_px(13.))
                        .text_color(color::ink())
                        .child(highlighted(&title, query, None)),
                )
                .children(archived),
        )
        .child(
            div()
                .flex()
                .gap(px(6.))
                .text_size(text_px(11.))
                .text_color(color::ink_faint())
                .child(div().min_w_0().truncate().cut(workspace))
                .child(div().flex_shrink_0().child(crate::sidebar::age(hit.updated_at))),
        )
        .children(excerpt)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn matches_ignore_case_and_land_on_the_original_characters() {
        assert_eq!(matches("Vulkan vulkan", "VULKAN"), [0..6, 7..13]);
        assert_eq!(matches("\u{212a} needle", "needle"), vec![4..10]);
        assert_eq!(matches("aaaa", "aa"), [0..2, 2..4]);
        assert_eq!(matches("caf\u{e9} CAF\u{c9}", "f\u{e9}"), [2..5, 8..11]);
        assert!(matches("nothing", "x").is_empty());
        assert!(matches("nothing", "").is_empty());
    }
}

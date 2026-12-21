//! A proposed or made change, drawn from its unified diff.

use gpui_kit::{
    AnyElement, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, prelude::FluentBuilder as _, px,
};

use crate::design::{color, type_};
use crate::i18n::t_with;

/// The most lines of a change drawn at once; a longer one says how many it left out.
const MAX_LINES: usize = 400;

enum Line<'a> {
    Added(&'a str),
    Removed(&'a str),
    Kept(&'a str),
    /// A hunk's `@@` header: where in the file what follows sits.
    Place(&'a str),
}

/// The lines of `diff` worth showing: file headers say what the card's title already says.
fn lines(diff: &str) -> impl Iterator<Item = Line<'_>> {
    diff.lines().filter_map(|line| {
        let header = ["diff ", "index ", "--- ", "+++ ", "\\ No newline"];
        if header.iter().any(|prefix| line.starts_with(prefix)) {
            return None;
        }
        Some(match line.as_bytes().first() {
            Some(b'+') => Line::Added(&line[1..]),
            Some(b'-') => Line::Removed(&line[1..]),
            Some(b'@') => Line::Place(line),
            Some(b' ') => Line::Kept(&line[1..]),
            _ => Line::Kept(line),
        })
    })
}

/// `diff` as tinted lines in a box that scrolls past `max_height`.
pub fn unified(id: impl Into<ElementId>, diff: &str, max_height: f32) -> AnyElement {
    let total = lines(diff).count();
    let rows = lines(diff).take(MAX_LINES).map(|line| {
        let (mark, text, tint, ink) = match line {
            Line::Added(text) => ("+", text, Some(color::ok().opacity(0.12)), color::ink()),
            Line::Removed(text) => ("-", text, Some(color::danger().opacity(0.12)), color::ink()),
            Line::Kept(text) => (" ", text, None, color::ink_muted()),
            Line::Place(text) => (" ", text, None, color::ink_faint()),
        };
        div()
            .flex()
            .px(px(8.))
            .when_some(tint, |row, tint| row.bg(tint))
            .text_color(ink)
            .child(
                div()
                    .w(px(14.))
                    .flex_shrink_0()
                    .text_color(color::ink_faint())
                    .child(mark),
            )
            .child(div().flex_shrink_0().whitespace_nowrap().child(text.to_string()))
    });
    let cut = (total > MAX_LINES).then(|| {
        div().px(px(8.)).py(px(4.)).text_color(color::ink_faint()).child(t_with(
            "drift.count.line.more",
            &[("count", &(total - MAX_LINES).to_string())],
        ))
    });

    div()
        .id(id)
        .max_h(px(max_height))
        .overflow_scroll()
        .rounded(px(8.))
        .border_1()
        .border_color(color::edge())
        .py(px(6.))
        .font_family(type_::code_font())
        .text_size(px(12.))
        .line_height(px(18.))
        .children(rows)
        .children(cut)
        .into_any_element()
}

//! A proposed or made change, drawn from its unified diff as the Code settings say.

use gpui_kit::{
    AnyElement, Div, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
};

use crate::design::{color, corner_px, px, type_};
use crate::i18n::t_with;
use crate::prefs::{Code, Indicator};

/// The most lines of a change drawn at once; a longer one says how many it left out.
const MAX_LINES: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Added,
    Removed,
    Kept,
    /// Lines left out between two hunks.
    Gap,
}

#[derive(Debug, PartialEq, Eq)]
struct Row<'a> {
    kind: Kind,
    /// The line in the new file, or the old one for a removed line.
    number: Option<u32>,
    text: &'a str,
}

/// Where the old and new sides of a hunk start, from its `@@ -a,b +c,d @@` header.
fn starts(header: &str) -> Option<(u32, u32)> {
    let mut parts = header.split_whitespace().skip(1);
    let mut side = |sign: char| -> Option<u32> { parts.next()?.strip_prefix(sign)?.split(',').next()?.parse().ok() };
    let old = side('-')?;
    Some((old, side('+')?))
}

/// The lines of `diff` worth showing, numbered: file headers say what the card's title already says.
fn rows(diff: &str) -> Vec<Row<'_>> {
    let header = ["diff ", "index ", "--- ", "+++ ", "\\ No newline"];
    let (mut old, mut new) = (1, 1);
    let mut rows = Vec::new();
    for line in diff
        .lines()
        .filter(|line| !header.iter().any(|prefix| line.starts_with(prefix)))
    {
        let (kind, text) = match line.as_bytes().first() {
            Some(b'@') => {
                (old, new) = starts(line).unwrap_or((old, new));
                if !rows.is_empty() {
                    rows.push(Row {
                        kind: Kind::Gap,
                        number: None,
                        text: "",
                    });
                }
                continue;
            }
            Some(b'+') => (Kind::Added, &line[1..]),
            Some(b'-') => (Kind::Removed, &line[1..]),
            Some(b' ') => (Kind::Kept, &line[1..]),
            _ => (Kind::Kept, line),
        };
        let number = if kind == Kind::Removed { old } else { new };
        old += u32::from(kind != Kind::Added);
        new += u32::from(kind != Kind::Removed);
        rows.push(Row {
            kind,
            number: Some(number),
            text,
        });
    }
    rows
}

/// The colour a changed line is marked in.
fn mark_color(kind: Kind) -> Option<Hsla> {
    match kind {
        Kind::Added => Some(color::ok()),
        Kind::Removed => Some(color::danger()),
        Kind::Kept | Kind::Gap => None,
    }
}

fn row(line: &Row<'_>, code: &Code) -> Div {
    if line.kind == Kind::Gap {
        return div()
            .my(px(4.))
            .border_t_1()
            .border_dashed()
            .border_color(color::edge());
    }
    let mark = mark_color(line.kind);
    let ink = if mark.is_some() {
        color::ink()
    } else {
        color::ink_muted()
    };
    let text = div().pr(px(12.)).child(code.untab(line.text));
    div()
        .flex()
        .pl(px(6.))
        .border_l_2()
        .border_color(gpui_kit::transparent_black())
        .text_color(ink)
        .when_some(
            mark.filter(|_| code.diff_indicator == Indicator::Background),
            |row, mark| row.bg(mark.opacity(0.1)),
        )
        .when_some(mark.filter(|_| code.diff_indicator == Indicator::Bars), |row, mark| {
            row.border_color(mark)
        })
        .when(code.diff_line_numbers, |row| {
            row.child(
                div()
                    .w(px(36.))
                    .flex_shrink_0()
                    .pr(px(8.))
                    .text_right()
                    .text_color(color::ink_faint())
                    .children(line.number.map(|number| number.to_string())),
            )
        })
        .when(code.diff_indicator == Indicator::Symbols, |row| {
            let symbol = match line.kind {
                Kind::Added => "+",
                Kind::Removed => "-",
                Kind::Kept | Kind::Gap => " ",
            };
            row.child(
                div()
                    .w(px(14.))
                    .flex_shrink_0()
                    .text_color(mark.unwrap_or_else(color::ink_faint))
                    .child(symbol),
            )
        })
        .child(if code.diff_word_wrap {
            text.flex_1().min_w_0()
        } else {
            text.flex_shrink_0().whitespace_nowrap()
        })
}

/// `diff` as marked lines in a box that scrolls past `max_height`.
pub fn unified(id: impl Into<ElementId>, diff: &str, max_height: f32) -> AnyElement {
    let code = type_::code();
    let rows = rows(diff);
    let cut = (rows.len() > MAX_LINES).then(|| {
        div().px(px(8.)).py(px(4.)).text_color(color::ink_faint()).child(t_with(
            "drift.count.line.more",
            &[("count", &(rows.len() - MAX_LINES).to_string())],
        ))
    });
    let size = code.size();

    div()
        .id(id)
        .max_h(px(max_height))
        .overflow_scroll()
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::edge())
        .py(px(6.))
        .font_family(type_::code_font())
        .text_size(px(size))
        .line_height(px((size * 1.5).round()))
        .children(rows.iter().take(MAX_LINES).map(|line| row(line, &code)))
        .children(cut)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_each_side_from_the_hunk_header() {
        let diff = "--- a/x\n+++ b/x\n@@ -10,3 +12,3 @@ fn x\n keep\n-old\n+new\n@@ -40 +42 @@\n tail";
        let numbered: Vec<_> = rows(diff).iter().map(|row| (row.kind, row.number)).collect();
        assert_eq!(
            numbered,
            [
                (Kind::Kept, Some(12)),
                (Kind::Removed, Some(11)),
                (Kind::Added, Some(13)),
                (Kind::Gap, None),
                (Kind::Kept, Some(42)),
            ]
        );
    }

    #[test]
    fn a_bare_change_counts_from_one() {
        assert_eq!(rows("+a\n+b").last().and_then(|row| row.number), Some(2));
    }
}

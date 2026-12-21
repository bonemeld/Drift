//! One message's row: a person's prompt as a bubble, a reply as its text and tool rows in the order written.

use drift_types::session::{Ending, Message, MessageStatus, MessageWithParts, Part, Role};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::{
    AnyElement, FontWeight, IntoElement, ParentElement as _, SharedString, StyleRefinement, Styled as _, div, px,
};

use super::groups::{At, Group};
use super::{COLUMN, Scene, tool};
use crate::design::{color, motion};
use crate::i18n::t;

/// A reply's own failure or interruption, as its row says it.
pub struct Problem {
    pub text: String,
    /// A stop or a pause, said on a quiet line; anything else is an error.
    pub interrupted: bool,
}

pub fn problem(info: &Message) -> Option<Problem> {
    if info.role != Role::Assistant {
        return None;
    }
    let failure = |fallback: &'static str| Problem {
        text: info.error.clone().unwrap_or_else(|| t(fallback).into()),
        interrupted: false,
    };
    match (info.status, info.ending) {
        (MessageStatus::Aborted, _) => Some(Problem {
            text: t("drift.message.interrupted").into(),
            interrupted: true,
        }),
        (MessageStatus::Paused, _) => Some(Problem {
            text: info.error.clone().unwrap_or_else(|| t("drift.message.paused").into()),
            interrupted: true,
        }),
        (MessageStatus::Error, _) => Some(failure("drift.message.turnFailed")),
        (MessageStatus::Done, Some(Ending::Length)) => Some(failure("drift.message.outputLimit")),
        (MessageStatus::Done, Some(Ending::Refused)) => Some(failure("drift.message.refused")),
        _ => None,
    }
}

pub fn user(message: &MessageWithParts, thinking: Option<Option<String>>) -> AnyElement {
    let mut text = String::new();
    let mut notices = Vec::new();
    for row in &message.parts {
        match &row.part {
            Part::Text { text: typed } => {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(typed);
            }
            Part::File { name, .. } => notices.push(file_chip(name)),
            Part::TaskResult {
                description, outcome, ..
            } => notices.push(notice(&format!("Subagent {outcome}"), description)),
            Part::ProcessExit {
                description, exit_code, ..
            } => {
                let what = exit_code.map_or("Background process stopped".into(), |code| {
                    format!("Background process exited {code}")
                });
                notices.push(notice(&what, description));
            }
            Part::Compaction { .. } => notices.push(divider(t("drift.context.compacted"))),
            _ => {}
        }
    }

    let column = div().flex().flex_col().items_end().gap(px(6.)).pt(px(12.)).pb(px(8.));
    let column = column.children(notices);
    let thinking = thinking.map(|heading| div().w_full().child(thinking_line(heading)));
    if text.trim().is_empty() {
        return column.children(thinking).into_any_element();
    }
    column
        .child(
            div()
                .max_w(px(COLUMN * 0.85))
                .rounded(px(8.))
                .border_1()
                .border_color(color::edge())
                .bg(color::surface())
                .px(px(12.))
                .py(px(6.))
                .text_size(px(15.))
                .line_height(px(24.75))
                .text_color(color::ink())
                .child(text),
        )
        .children(thinking)
        .into_any_element()
}

fn notice(what: &str, description: &str) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.8))
        .child(div().text_color(color::ink_faint()).child(what.to_string()))
        .child(
            div()
                .text_color(color::ink())
                .font_weight(FontWeight::MEDIUM)
                .child(description.to_string()),
        )
        .into_any_element()
}

fn file_chip(name: &str) -> AnyElement {
    div()
        .rounded(px(6.))
        .border_1()
        .border_color(color::edge())
        .px(px(8.))
        .py(px(2.))
        .text_size(px(12.))
        .text_color(color::ink_muted())
        .child(name.to_string())
        .into_any_element()
}

/// A line across the column with a word in it, where the conversation changes footing.
fn divider(label: &str) -> AnyElement {
    let rule = || div().flex_1().h(px(1.)).bg(color::edge());
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(8.))
        .text_size(px(12.))
        .text_color(color::ink_faint())
        .child(rule())
        .child(label.to_string())
        .child(rule())
        .into_any_element()
}

/// A reply: its groups in order, what went wrong with it, and while it is the turn's newest, that it thinks.
pub fn assistant(scene: &Scene, index: usize, groups: &[Group], thinking: Option<Option<String>>) -> AnyElement {
    let message = &scene.transcript.messages[index];
    let quiet = groups.is_empty() && thinking.is_none() && !message.info.summary;
    // A reply whose calls all joined the group above, with nothing of its own to say, takes no room.
    if quiet && problem(&message.info).is_none() {
        return div().into_any_element();
    }
    let rows = groups.iter().filter_map(|group| match group {
        Group::Explored(members) => tool::explored(scene, members),
        Group::Run(members) => tool::run(scene, members),
        Group::Part(at) => part(scene, *at),
    });
    let problem = problem(&message.info).map(|problem| match problem.interrupted {
        true => div()
            .text_size(px(12.8))
            .text_color(color::ink_faint())
            .child(problem.text)
            .into_any_element(),
        false => div()
            .rounded(px(8.))
            .bg(color::danger().opacity(0.08))
            .px(px(12.))
            .py(px(8.))
            .text_size(px(14.))
            .text_color(color::danger())
            .child(problem.text)
            .into_any_element(),
    });

    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .py(px(4.))
        .children(message.info.summary.then(|| divider(t("drift.context.compacted"))))
        .children(rows)
        .children(problem)
        .children(thinking.map(thinking_line))
        .into_any_element()
}

fn part(scene: &Scene, at: At) -> Option<AnyElement> {
    let row = scene.transcript.part(at)?;
    match &row.part {
        Part::Text { text } => Some(markdown(&row.id, text, &scene.transcript.style)),
        Part::ToolCall { .. } => tool::call_row(scene, at, row),
        Part::File { name, .. } => Some(file_chip(name)),
        Part::Compaction { .. } => Some(divider(t("drift.context.compacted"))),
        _ => None,
    }
}

fn markdown(id: &str, text: &str, style: &TextViewStyle) -> AnyElement {
    div()
        .text_size(px(15.))
        .line_height(px(24.75))
        .text_color(color::ink())
        .child(
            TextView::markdown(SharedString::from(id.to_string()), text.to_string())
                .style(style.clone())
                .selectable(true)
                .inline_code_style(StyleRefinement::default().bg(gpui_kit::transparent_black()).px(px(0.))),
        )
        .into_any_element()
}

/// "Thinking", breathing, and the heading of what the model is reasoning about when it wrote one.
fn thinking_line(heading: Option<String>) -> AnyElement {
    let label = div()
        .text_size(px(14.))
        .text_color(color::ink_faint())
        .child(t("drift.chat.thinking"));
    let heading = heading.map(|heading| {
        div()
            .min_w_0()
            .truncate()
            .text_size(px(14.))
            .text_color(color::ink_muted())
            .child(heading)
    });
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .py(px(4.))
        .child(motion::breathe(label, "thinking"))
        .children(heading)
        .into_any_element()
}

/// The first heading in a reasoning text: a Markdown heading, or a line that is all bold.
pub fn reasoning_heading(text: &str) -> Option<String> {
    let heading = text.lines().find_map(|line| {
        let line = line.trim();
        let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with([' ', '\t']) {
            return Some(line[hashes..].trim().trim_end_matches('#').trim());
        }
        let bold = line.strip_prefix("**").and_then(|rest| rest.strip_suffix("**"));
        bold.or_else(|| line.strip_prefix("__").and_then(|rest| rest.strip_suffix("__")))
    })?;
    let cleaned: String = heading
        .chars()
        .filter(|character| !matches!(character, '*' | '_' | '`' | '~'))
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    (!cleaned.is_empty()).then_some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::reasoning_heading;

    #[test]
    fn a_reasoning_heading_is_its_first_heading_or_bold_line() {
        assert_eq!(
            reasoning_heading("## Planning the `fix`\nmore").as_deref(),
            Some("Planning the fix")
        );
        assert_eq!(
            reasoning_heading("intro\n**Checking tests**\n").as_deref(),
            Some("Checking tests")
        );
        assert_eq!(reasoning_heading("#hashtag and plain text"), None);
    }
}

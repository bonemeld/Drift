//! One message's row: a person's prompt as a bubble, a reply as its text and tool rows in the order written.

use drift_types::session::{Ending, Message, MessageStatus, MessageWithParts, Part, PartRow, Role};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Stateful, StatefulInteractiveElement as _, StyleRefinement, Styled as _, div, prelude::FluentBuilder as _, px, svg,
};

use super::groups::{At, Group};
use super::{COLUMN, MESSAGE, Scene, TranscriptEvent, Undo, file, tool};
use crate::clock::time_of_day;
use crate::design::{color, control, motion};
use crate::i18n::{t, t_with};
use crate::tools::agent_label;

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

/// What a message says in words: its text parts, a prompt's line by line, a reply's paragraph by paragraph.
pub fn text(message: &MessageWithParts) -> String {
    let between = match message.info.role {
        Role::User => "\n",
        Role::Assistant => "\n\n",
    };
    let words: Vec<&str> = message
        .parts
        .iter()
        .filter_map(|row| match &row.part {
            Part::Text { text } if !text.trim().is_empty() => Some(text.as_str()),
            _ => None,
        })
        .collect();
    words.join(between)
}

pub fn user(scene: &Scene, message: &MessageWithParts, thinking: Option<Option<String>>) -> AnyElement {
    let text = text(message);
    let mut notices = Vec::new();
    let mut files = Vec::new();
    for row in &message.parts {
        match &row.part {
            Part::File { .. } => files.extend(sent(scene, row)),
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
    let files = (!files.is_empty()).then(|| {
        div()
            .max_w(px(COLUMN * 0.85))
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(px(6.))
            .children(files)
    });
    if text.trim().is_empty() && files.is_none() {
        return column.children(thinking).into_any_element();
    }
    let bubble = (!text.trim().is_empty()).then(|| {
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
            .child(text.clone())
    });
    column
        .children(files)
        .children(bubble)
        .child(user_actions(scene, message, text))
        .children(thinking)
        .into_any_element()
}

/// A file part as sent.
fn sent(scene: &Scene, row: &PartRow) -> Option<AnyElement> {
    let Part::File {
        mime, name, url, path, ..
    } = &row.part
    else {
        return None;
    };
    let file = file::Sent {
        id: &row.id,
        mime,
        name,
        url,
        path: path.as_deref(),
    };
    Some(file::view(scene, file))
}

/// A small icon button in a message's footer.
fn action(id: String, icon: &'static str, hint: String) -> Stateful<Div> {
    let button = div()
        .id(SharedString::from(id))
        .rounded(px(4.))
        .p(px(2.))
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .child(svg().path(icon).size(px(14.)).text_color(color::ink_faint()));
    control::hinted(button, hint)
}

/// A message's footer, shown while the pointer is on its message.
fn footer(scene: &Scene) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(11.2))
        .text_color(color::ink_faint())
        .when(!scene.transcript.reveals_all(), |footer| {
            footer.invisible().group_hover(MESSAGE, |footer| footer.visible())
        })
}

/// Under a prompt: who it went to and when, Undo back to it (Shift keeps the files), and Copy.
fn user_actions(scene: &Scene, message: &MessageWithParts, text: String) -> AnyElement {
    let info = &message.info;
    let model = info
        .model
        .as_ref()
        .map(|model| scene.transcript.model_name(model).to_string());
    let said: Vec<String> = [
        Some(agent_label(info.agent.as_deref().unwrap_or("build"))),
        model,
        Some(time_of_day(info.created_at)),
    ]
    .into_iter()
    .flatten()
    .filter(|piece| !piece.is_empty())
    .collect();
    let (entity, id, restored) = (scene.entity.clone(), info.id.clone(), text.clone());
    let hint = format!(
        "{}\n{}",
        t("drift.message.revertHere"),
        t("drift.message.revertKeepFiles")
    );
    let undo = action(format!("undo-{}", info.id), "icons/undo-2.svg", hint).on_click(move |event, _, cx| {
        let revert = TranscriptEvent::Revert(Undo {
            message_id: id.clone(),
            keep_files: event.modifiers().shift,
            text: restored.clone(),
        });
        entity.update(cx, |_, cx| cx.emit(revert));
    });
    let copy = action(
        format!("copy-{}", info.id),
        "icons/copy.svg",
        t("drift.message.copy").into(),
    )
    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())));

    footer(scene)
        .child(said.join(" · "))
        .child(undo)
        .child(copy)
        .into_any_element()
}

/// Under a turn's last reply: the model, tokens, speed, cost and time it took, Copy, and Fork from here.
fn reply_actions(scene: &Scene, message: &MessageWithParts) -> AnyElement {
    let info = &message.info;
    let compact = |count: u64| match count {
        1000.. => format!("{:.1}k", count as f64 / 1000.),
        _ => count.to_string(),
    };
    let tokens = t_with(
        "drift.message.tokenCounts",
        &[
            ("input", &compact(info.usage.input)),
            ("output", &compact(info.usage.output)),
        ],
    );
    let rate = info
        .generation_ms
        .filter(|ms| *ms > 0 && info.usage.output > 0)
        .map(|ms| format!("{:.1}", info.usage.output as f64 / (ms as f64 / 1000.)))
        .map(|rate| t_with("drift.message.tokensPerSecond", &[("rate", &rate)]));
    let cost = (info.cost > 0.).then(|| format!("${:.3}", info.cost));
    let took = info.finished_at.and_then(|end| {
        let seconds = ((end - info.created_at + 500) / 1000).max(1);
        tool::duration_label(seconds * 1000)
    });
    let model = info
        .model
        .as_ref()
        .map(|model| scene.transcript.model_name(model).to_string());
    let said = [model, Some(tokens), rate, cost, took]
        .into_iter()
        .flatten()
        .map(|piece| div().child(piece));

    let copied = text(message);
    let copy = action(
        format!("copy-{}", info.id),
        "icons/copy.svg",
        t("drift.message.copyResponse").into(),
    )
    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone())));
    let (entity, id) = (scene.entity.clone(), info.id.clone());
    let fork = action(
        format!("fork-{}", info.id),
        "icons/git-branch.svg",
        t("drift.message.forkHere").into(),
    )
    .on_click(move |_, _, cx| {
        let fork = TranscriptEvent::Fork { message_id: id.clone() };
        entity.update(cx, |_, cx| cx.emit(fork));
    });

    footer(scene)
        .gap(px(12.))
        .children(said)
        .child(copy)
        .child(fork)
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
pub fn assistant(
    scene: &Scene,
    index: usize,
    groups: &[Group],
    thinking: Option<Option<String>>,
    ends_turn: bool,
) -> AnyElement {
    let message = &scene.transcript.messages[index];
    let quiet = groups.is_empty() && thinking.is_none() && !message.info.summary && !ends_turn;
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
        .children(ends_turn.then(|| reply_actions(scene, message)))
        .children(thinking.map(thinking_line))
        .into_any_element()
}

fn part(scene: &Scene, at: At) -> Option<AnyElement> {
    let row = scene.transcript.part(at)?;
    match &row.part {
        Part::Text { text } => Some(markdown(&row.id, text, &scene.transcript.style)),
        Part::ToolCall { .. } => tool::call_row(scene, at, row),
        Part::File { .. } => sent(scene, row),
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

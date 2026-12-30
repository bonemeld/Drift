//! One message's row: a person's prompt as a bubble, a reply as its text and tool rows in the order written.

use std::time::Duration;

use drift_types::session::{Ending, Message, MessageStatus, MessageWithParts, Part, PartRow, Role};
use gpui_kit::component::text::{TextViewMotion, TextViewStyle};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, div, prelude::FluentBuilder as _, svg,
};

use super::groups::{At, Group};
use super::{
    COLUMN, MESSAGE, Scene, TranscriptEvent, Undo, edited, file, findings, note, orchestrated, refusal, retry, tool,
};
use crate::clock::time_of_day;
use crate::design::{
    Area, color, control, corner_px, icon_px, motion, px, reach, shimmer, slim, text_in, text_px, touch, type_,
};
use crate::i18n::{t, t_with};
use crate::paths::Words;
use crate::prose;
use crate::thinking;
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

/// The part that says the turn went on after this reply was cut off at its output limit.
fn carried_on(message: &MessageWithParts) -> Option<&PartRow> {
    let cut = message.info.role == Role::Assistant && message.info.ending == Some(Ending::Length);
    let mut parts = message.parts.iter().filter(|_| cut);
    parts.find(|row| matches!(row.part, Part::Continuation { .. }))
}

/// What went wrong with the reply at `index`. A reply cut off at its output limit ends the turn only when the turn
/// stops there: until then it may go on, and once it did nothing went wrong.
pub(super) fn problem_at(messages: &[MessageWithParts], index: usize, running: bool) -> Option<Problem> {
    let message = &messages[index];
    let undecided = running && index + 1 == messages.len() && message.info.ending == Some(Ending::Length);
    (!undecided && carried_on(message).is_none())
        .then(|| problem(&message.info))
        .flatten()
}

/// The quiet line under a reply the turn carried on from.
fn going_on(scene: &Scene, index: usize) -> Option<AnyElement> {
    let message = &scene.transcript.messages[index];
    let row = carried_on(message)?;
    let limit = t("drift.message.outputLimit");
    let said = message.info.error.clone().unwrap_or_else(|| limit.into());
    let body = div().text_color(color::ink_muted()).child(said);
    let note = note::Note::new(&row.id, "icons/info.svg", t("drift.turn.continued"), limit).body(body);
    Some(note.render(scene, index).into_any_element())
}

/// Whether the reply at `index` has a line of its own to draw under its groups.
pub(super) fn has_word(transcript: &super::Transcript, index: usize) -> bool {
    transcript.problem(index).is_some() || carried_on(&transcript.messages[index]).is_some()
}

/// What a message says in words: its text parts, a prompt's line by line, a reply's paragraph by paragraph.
pub fn text(message: &MessageWithParts) -> String {
    let between = match message.info.role {
        Role::User => "\n",
        Role::Assistant => "\n\n",
    };
    let words: Vec<_> = message
        .parts
        .iter()
        .filter_map(|row| match &row.part {
            Part::Text { text } => Some(orchestrated::prose(text)),
            _ => None,
        })
        .filter(|words| !words.trim().is_empty())
        .collect();
    words.join(between)
}

/// Whether a prompt was written by an agent or the engine, not typed.
fn generated(message: &MessageWithParts) -> bool {
    message.info.from_agent || message.parts.iter().any(|row| matches!(row.part, Part::Nudge { .. }))
}

fn prompt_pasted(message: &MessageWithParts, text: &str) -> bool {
    !generated(message) && prose::pasted(text)
}

/// A prompt's words as Markdown to draw.
pub(super) fn drawn_prompt(message: &MessageWithParts) -> String {
    let text = text(message);
    let drawn = match (generated(message), prose::pasted(&text)) {
        (true, _) => prose::written(&text),
        (false, true) => return prose::verbatim(&text),
        (false, false) => prose::typed(&text),
    };
    crate::highlight::fences(&drawn).into_owned()
}

/// A part of a reply as Markdown to draw.
pub(super) fn drawn(text: &str) -> String {
    crate::highlight::fences(&prose::written(text)).into_owned()
}

/// `element` at the right of the column, never wider than it.
pub(super) fn on_the_right(element: Div) -> Div {
    div().w_full().flex().justify_end().child(element)
}

/// What stands in the column, for the room between two of them.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    /// One line of work: a call, a thought, a note. Those follow each other as the rows of a list.
    Line,
    /// Words, a card, a footer.
    Block,
    Prompt,
}

fn room(above: Option<Kind>, below: Kind) -> f32 {
    match (above, below) {
        (None, _) | (Some(Kind::Line), Kind::Line) => 0.,
        (_, Kind::Prompt) => 24.,
        _ => 12.,
    }
}

/// `rows` one under another, `above` being what the message over them ends with.
fn stacked(above: Option<Kind>, rows: Vec<(Kind, AnyElement)>) -> Div {
    let mut above = above;
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .children(rows.into_iter().map(move |(kind, row)| {
            let over = room(above.replace(kind), kind);
            div().min_w_0().mt(px(over)).child(row)
        }))
}

fn group_kind(transcript: &super::Transcript, group: &Group) -> Kind {
    let Group::Part(at) = group else {
        return Kind::Line;
    };
    let Some(row) = transcript.part(*at) else {
        return Kind::Line;
    };
    match &row.part {
        Part::Reasoning { .. } => Kind::Line,
        part if note::rides(part) => Kind::Line,
        Part::ToolCall { .. } if !transcript.call(&row.part).is_some_and(|call| findings::is_card(&call)) => Kind::Line,
        _ => Kind::Block,
    }
}

/// What the message at `index` ends with, which draws something.
pub(super) fn ends_with(transcript: &super::Transcript, index: usize) -> Kind {
    let message = &transcript.messages[index];
    if message.info.role == Role::User {
        let own = message.parts.iter().any(|row| !note::rides(&row.part));
        return if own { Kind::Prompt } else { Kind::Line };
    }
    if message.info.summary || transcript.ends_turn(index) || transcript.problem(index).is_some() {
        return Kind::Block;
    }
    if carried_on(message).is_some() {
        return Kind::Line;
    }
    let last = transcript.groups.get(index).and_then(|groups| groups.last());
    last.map_or(Kind::Line, |group| group_kind(transcript, group))
}

pub fn user(scene: &Scene, index: usize, thinking: Option<Option<String>>) -> AnyElement {
    let message = &scene.transcript.messages[index];
    // Once its summary is written, that row marks the compaction; the prompt's line stands in until then.
    let summarised = scene
        .transcript
        .messages
        .get(index + 1)
        .is_some_and(|next| next.info.summary);
    let mut compactions = Vec::new();
    let mut files = Vec::new();
    for row in &message.parts {
        match &row.part {
            Part::File { .. } => files.extend(sent(scene, row)),
            Part::Compaction { .. } if !summarised => compactions.push(divider(t("drift.context.compacted"))),
            _ => {}
        }
    }

    let mut rows: Vec<(Kind, AnyElement)> = Vec::new();
    let groups = scene.transcript.groups.get(index).into_iter().flatten();
    rows.extend(groups.filter_map(|group| drawn_group(scene, group)));
    let after = compactions
        .into_iter()
        .chain(thinking.map(|heading| thinking_line(scene, heading)));
    let after: Vec<(Kind, AnyElement)> = after.map(|row| (Kind::Block, row)).collect();
    let above = scene.transcript.above(index);
    let prompt = div().flex().flex_col().items_end().gap(px(6.));
    if let Some((note, text)) = note::own(scene, index, message) {
        let found = scene.transcript.found_in(&message.info.id);
        let prompt = prompt
            .child(tool::tinted(note, found))
            .child(user_actions(scene, message, text));
        rows.push((Kind::Prompt, prompt.into_any_element()));
        rows.extend(after);
        return stacked(above, rows).into_any_element();
    }
    let text = text(message);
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
        rows.extend(after);
        return stacked(above, rows).into_any_element();
    }
    let bubble = (!text.trim().is_empty()).then(|| {
        let mut style = scene.transcript.style.clone();
        if prompt_pasted(message, &text) {
            style.code_block = StyleRefinement::default()
                .bg(gpui_kit::transparent_black())
                .border_color(gpui_kit::transparent_black())
                .p(px(0.));
        }
        let bubble = div()
            .max_w(px(COLUMN * 0.85))
            .min_w_0()
            .rounded(corner_px(8.))
            .border_1()
            .border_color(color::edge())
            .bg(color::surface())
            .px(px(12.))
            .py(px(6.))
            .child(words(
                scene,
                &message.info.id,
                drawn_prompt(message),
                (color::ink(), style),
            ));
        on_the_right(bubble)
    });
    let prompt = prompt
        .children(files)
        .children(bubble)
        .child(user_actions(scene, message, text));
    rows.push((Kind::Prompt, prompt.into_any_element()));
    rows.extend(after);
    stacked(above, rows).into_any_element()
}

/// A file part as sent.
fn sent(scene: &Scene, row: &PartRow) -> Option<AnyElement> {
    let Part::File {
        mime,
        name,
        url,
        path,
        media,
        ..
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
        media: media.as_ref(),
    };
    Some(file::view(scene, file))
}

/// A small icon button in a message's footer.
fn action(id: String, icon: &'static str, hint: String) -> Stateful<Div> {
    let button = div()
        .id(SharedString::from(id))
        .rounded(corner_px(4.))
        .p(reach(2., 7.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_faint()));
    control::hinted(button, hint)
}

/// A message's footer, shown while the pointer is on its message.
fn footer(scene: &Scene) -> Div {
    div()
        .flex()
        .when(touch(), |footer| footer.flex_wrap())
        .items_center()
        .gap(px(8.))
        .text_size(text_px(11.))
        .text_color(color::ink_faint())
        .when(!scene.transcript.reveals_all() && !touch(), |footer| {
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
        .filter(|ms| *ms > 0 && info.usage.output > 0 && !slim())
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
    let said = [model, (!slim()).then_some(tokens), rate, cost, took]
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

    let gap = px(if slim() { 8. } else { 12. });
    let buttons = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(if touch() { px(0.) } else { gap })
        .child(copy)
        .children(scene.transcript.reads.then(|| read_button(scene, &info.id)))
        .child(fork);
    footer(scene).gap(gap).children(said).child(buttons).into_any_element()
}

/// Reads the reply aloud, or stops while it is being read.
fn read_button(scene: &Scene, id: &str) -> AnyElement {
    let reading = scene.transcript.reading.as_deref() == Some(id);
    let (icon, hint) = match reading {
        true => ("icons/stop.svg", "drift.voice.read.stop"),
        false => ("icons/volume-2.svg", "drift.voice.read.play"),
    };
    let (entity, message) = (scene.entity.clone(), id.to_string());
    action(format!("read-{id}"), icon, t(hint).into())
        .on_click(move |_, _, cx| {
            let read = TranscriptEvent::ReadAloud(message.clone());
            entity.update(cx, |_, cx| cx.emit(read));
        })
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
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .child(rule())
        .child(label.to_string())
        .child(rule())
        .into_any_element()
}

/// What went wrong with a reply: a quiet line for a stop or a pause, the refusal notice, or the error; a summary
/// that failed while it is the conversation's last word offers to compact again.
fn trouble(scene: &Scene, index: usize) -> Option<AnyElement> {
    let message = &scene.transcript.messages[index];
    let problem = scene.transcript.problem(index)?;
    if problem.interrupted {
        return Some(divider(&problem.text));
    }
    if message.info.ending == Some(Ending::Refused) {
        return Some(refusal::notice(scene, index, problem.text));
    }
    let error = div()
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::danger().opacity(0.4))
        .bg(color::danger().opacity(0.1))
        .px(px(12.))
        .py(px(8.))
        .text_size(text_px(14.))
        .text_color(color::danger())
        .child(problem.text);
    let last_word = index + 1 == scene.transcript.messages.len() && !scene.transcript.running;
    let retry = (message.info.summary && last_word)
        .then(|| compaction_retry(scene, index))
        .flatten();
    Some(
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.))
            .child(error)
            .children(retry)
            .into_any_element(),
    )
}

/// Undoes the compaction prompt before a failed summary and compacts again.
fn compaction_retry(scene: &Scene, index: usize) -> Option<AnyElement> {
    let boundary = scene.transcript.messages[..index]
        .iter()
        .rev()
        .find(|message| message.info.role == Role::User)
        .filter(|message| {
            message
                .parts
                .iter()
                .any(|row| matches!(row.part, Part::Compaction { .. }))
        })?;
    let (entity, boundary) = (scene.entity.clone(), boundary.info.id.clone());
    let button = div()
        .id(SharedString::from(format!("compact-again-{index}")))
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::edge())
        .px(px(8.))
        .py(px(4.))
        .text_size(text_px(12.))
        .text_color(color::ink_muted())
        .cursor_pointer()
        .hover(|button| {
            button
                .text_color(color::ink())
                .border_color(color::accent().opacity(0.5))
        })
        .on_click(move |_, _, cx| {
            let retry = TranscriptEvent::RetryCompaction {
                boundary: boundary.clone(),
            };
            entity.update(cx, |_, cx| cx.emit(retry));
        })
        .child(t("drift.message.compactionRetry"));
    Some(button.into_any_element())
}

/// A summary's fold: a line across the column saying it compacted (or is compacting, or failed); open, the summary.
fn summary_fold(scene: &Scene, index: usize, inside: AnyElement, writing: bool) -> AnyElement {
    let message = &scene.transcript.messages[index];
    let failed = scene
        .transcript
        .problem(index)
        .is_some_and(|problem| !problem.interrupted);
    let key = format!("summary-{}", message.info.id);
    let look = &scene.transcript.look;
    // A failed summary stays open so its error and retry are seen; one that does not fold is always open.
    let open = !look.summaries_fold
        || scene
            .transcript
            .opened(&key)
            .unwrap_or(failed || !look.summaries_folded);
    let foldable = look.summaries_fold;
    let label = match (writing, failed) {
        (true, _) => t("drift.context.compacting"),
        (false, true) => t("drift.message.compactionFailed"),
        (false, false) => t("drift.message.compactedSummary"),
    };
    let rule = || div().flex_1().h(px(1.)).bg(color::edge());
    let (entity, toggled) = (scene.entity.clone(), key.clone());
    let line = div()
        .id(SharedString::from(key))
        .w_full()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(4.))
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .when(foldable, |line| {
            line.cursor_pointer()
                .hover(|line| line.text_color(color::ink_muted()))
                .on_click(move |_, _, cx| {
                    entity.update(cx, |transcript, cx| transcript.toggle(&toggled, open, index, cx));
                })
        })
        .child(rule())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(foldable, |label| {
                    label.child(motion::chevron(open, 12., color::ink_faint()))
                })
                .child(match writing {
                    true => shimmer(div(), SharedString::from(format!("compacting-{index}")), label),
                    false => label.into_any_element(),
                }),
        )
        .child(rule());
    let inside = open.then(|| {
        div()
            .mt(px(8.))
            .border_l_2()
            .border_color(color::edge())
            .pl(px(12.))
            .child(inside)
    });
    div().flex().flex_col().child(line).children(inside).into_any_element()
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
    if scene.transcript.silent(index) {
        return div().into_any_element();
    }
    let drawn = groups.iter().filter_map(|group| drawn_group(scene, group));
    let mut rows: Vec<(Kind, AnyElement)> = drawn.collect();
    rows.extend(going_on(scene, index).map(|row| (Kind::Line, row)));
    let mut block = |row: Option<AnyElement>| rows.extend(row.map(|row| (Kind::Block, row)));
    block(trouble(scene, index));
    if ends_turn {
        block(
            (scene.transcript.look.edited_files)
                .then(|| edited::card(scene, index))
                .flatten(),
        );
        block(Some(reply_actions(scene, message)));
    }
    let above = scene.transcript.above(index);
    // A summary being written says so on its own line, in place of Thinking.
    if message.info.summary {
        let inside = stacked(None, rows).into_any_element();
        let fold = summary_fold(scene, index, inside, thinking.is_some());
        return stacked(above, vec![(Kind::Block, fold)]).into_any_element();
    }
    rows.extend(thinking.map(|heading| (Kind::Line, thinking_line(scene, heading))));
    stacked(above, rows).into_any_element()
}

fn drawn_group(scene: &Scene, group: &Group) -> Option<(Kind, AnyElement)> {
    let row = match group {
        Group::Explored(members) => tool::explored(scene, members),
        Group::Run(members) => tool::run(scene, members),
        Group::Part(at) => part(scene, *at),
    };
    Some((group_kind(scene.transcript, group), row?))
}

/// One part's own row, in the column or among a group's.
pub(super) fn part(scene: &Scene, at: At) -> Option<AnyElement> {
    let row = scene.transcript.part(at)?;
    match &row.part {
        Part::Text { text } => Some(said(scene, at, row, text)),
        Part::Reasoning { text, .. } => Some(reasoning(scene, at, row, text)),
        Part::ToolCall { .. } => tool::call_row(scene, at, row),
        Part::File { .. } => sent(scene, row),
        Part::Compaction { .. } => Some(divider(t("drift.context.compacted"))),
        _ => note::line(scene, at.message, row),
    }
}

/// A reply's words, and apart from them the status an orchestrator ends with.
fn said(scene: &Scene, at: At, row: &PartRow, text: &str) -> AnyElement {
    let words = orchestrated::prose(text);
    let Some(status) = orchestrated::note(scene, at.message, row, text) else {
        return markdown(scene, &row.id, &words);
    };
    let words = (!words.trim().is_empty()).then(|| markdown(scene, &row.id, &words));
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(words)
        .child(status)
        .into_any_element()
}

pub(super) fn markdown(scene: &Scene, id: &str, text: &str) -> AnyElement {
    let style = scene.transcript.style.clone();
    words(scene, id, drawn(text), (color::ink(), style))
}

/// About how many characters a word and its space are.
const WORD: u32 = 6;

fn words(scene: &Scene, id: &str, text: String, (ink, style): (gpui_kit::Hsla, TextViewStyle)) -> AnyElement {
    let entity = scene.entity.downgrade();
    let follow =
        move |url: &SharedString, event: &gpui_kit::ClickEvent, _: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            if crate::preview::follows(event) {
                let link = TranscriptEvent::FollowLink(url.to_string());
                entity.update(cx, |_, cx| cx.emit(link)).ok();
            }
        };
    let look = &scene.transcript.look;
    let live = look.reveal && motion::enabled() && scene.transcript.live_part() == Some(id);
    let state = scene.transcript.marked_view(id, &text).cloned();
    let character = Duration::from_secs(1) / look.reveal_speed.max(1);
    let place = scene.transcript.place();
    div()
        .text_size(text_in(Area::Conversation, 15.))
        .line_height(text_in(Area::Conversation, 24.75))
        .text_color(ink)
        .child(Words::new(id.to_string(), text, state, move |words| {
            words
                .style(style)
                .when(live, |words| {
                    let fade = TextViewMotion::default().with_stream_fade(character * 60);
                    words.motion(fade.with_stream_fade_stagger(character * WORD))
                })
                .code_block_actions(|block, _, _| code_corner(block.lang(), block.code()))
                .selectable(true)
                .image_source(move |address| place.source(address))
                .on_link_click(follow)
                .inline_code_style(StyleRefinement::default().bg(gpui_kit::transparent_black()).px(px(0.)))
        }))
        .into_any_element()
}

/// A code block's corner: its language, and Copy.
fn code_corner(language: Option<SharedString>, code: SharedString) -> Div {
    let copy = action(
        "copy-code".into(),
        "icons/copy.svg",
        t("drift.markdown.copyCode").into(),
    )
    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(code.to_string())));
    let language = language.unwrap_or_default();
    if language == prose::PASTE {
        return div();
    }
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(text_px(11.))
        .line_height(px(16.))
        .font_family(type_::ui_font())
        .text_color(color::ink_faint())
        .child(crate::highlight::called(&language).to_string())
        .child(copy)
}

/// What the model reasoned, folded to "Thought" and its heading; "Thinking", with light crossing it, while it still writes it.
fn reasoning(scene: &Scene, at: At, row: &PartRow, text: &str) -> AnyElement {
    let live = scene.transcript.live_part() == Some(&row.id);
    let open = scene.transcript.opened(&row.id).unwrap_or(false);
    let word = match live {
        true => {
            let id = SharedString::from(format!("reasoning-{}", row.id));
            shimmer(div(), id, t("drift.reasoning.thinking"))
        }
        false => div().child(t("drift.reasoning.thought")).into_any_element(),
    };
    let heading =
        reasoning_heading(text).map(|heading| div().min_w_0().truncate().text_color(color::ink_muted()).child(heading));
    let (entity, key) = (scene.entity.clone(), row.id.clone());
    let line = tool::header(SharedString::from(format!("thought-{}", row.id)), open)
        .text_color(color::ink_faint())
        .on_click(move |_, _, cx| {
            entity.update(cx, |transcript, cx| transcript.toggle(&key, open, at.message, cx));
        })
        .child(super::tool::row_icon("icons/brain.svg"))
        .child(word)
        .children(heading)
        .child(tool::end(None, None, None, None, Some(tool::chevron(open))));
    let body = open.then(|| {
        div()
            .mt(px(6.))
            .border_l_2()
            .border_color(color::edge())
            .pl(px(12.))
            .child(words(
                scene,
                &row.id,
                drawn(text),
                (color::ink_muted(), scene.transcript.style.clone()),
            ))
    });
    div().flex().flex_col().child(line).children(body).into_any_element()
}

/// The thinking indicator, and the heading of what the model is reasoning about when it wrote one; while the turn
/// waits to retry, the retry line in its place.
fn thinking_line(scene: &Scene, heading: Option<String>) -> AnyElement {
    if let Some(retry) = &scene.transcript.retry {
        return retry::line(scene, retry);
    }
    let look = &scene.transcript.look;
    let mark = match scene.transcript.waits.clone().filter(|_| look.waiting) {
        Some(waits) => {
            return div()
                .py(px(4.))
                .child(thinking::waiting("waits", &look.thinking, waits))
                .into_any_element();
        }
        None => thinking::indicator("thinking", &look.thinking),
    };
    let heading = heading.map(|heading| {
        div()
            .min_w_0()
            .truncate()
            .text_size(text_px(14.))
            .text_color(color::ink_muted())
            .child(heading)
    });
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .py(px(4.))
        .child(mark)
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
    use drift_types::session::MessageWithParts;
    use serde_json::{Value, json};

    use super::{problem_at, reasoning_heading};

    fn cut_off(id: &str, parts: Value) -> MessageWithParts {
        serde_json::from_value(json!({
            "id": id, "sessionId": "s", "role": "assistant", "status": "done", "ending": "length", "cost": 0.0,
            "error": "The reply stopped at the output limit (32000 tokens).", "createdAt": 0, "finishedAt": 1,
            "usage": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 }, "parts": parts,
        }))
        .unwrap()
    }

    #[test]
    fn a_reply_cut_off_at_its_limit_failed_only_when_the_turn_ended_there() {
        let note = json!([{ "id": "n", "messageId": "a", "sessionId": "s", "type": "continuation", "text": "Go on" }]);
        let messages = [cut_off("a", note), cut_off("b", json!([]))];
        let failed = |index, running| problem_at(&messages, index, running).is_some();

        assert!(!failed(0, true), "the turn went on after it");
        assert!(!failed(0, false), "and that stays so once the turn is over");
        assert!(!failed(1, true), "while the turn runs it may still go on");
        assert!(failed(1, false), "the turn ended at the limit");
    }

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

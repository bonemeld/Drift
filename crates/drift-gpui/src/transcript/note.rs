//! Notes on a prompt: what rides along with it (a worker's result, a command that ended, a change in the
//! instructions, a plugin's context), and prompts no one typed as text (an answer, the engine's nudge, a slash
//! command). Each folds to a line, an icon, a label and a preview; open, it shows the rest.

use std::path::PathBuf;

use drift_types::session::{Clarified, InstructionChange, MessageWithParts, Part, PartRow};
use gpui_kit::{
    AnyElement, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
};

use super::{Scene, TranscriptEvent, message, tool};
use crate::design::{color, px, text_px, type_};
use crate::i18n::{t, t_with};
use crate::tools::Kind;

/// A note's widest, as Drift's `min(85%, 28rem)`.
const WIDEST: f32 = 448.;

pub(super) struct Note {
    /// The part it stands for, which keeps whether it is open.
    key: String,
    icon: &'static str,
    label: AnyElement,
    preview: String,
    body: Option<AnyElement>,
}

impl Note {
    pub(super) fn new(
        key: &str,
        icon: &'static str,
        label: impl Into<SharedString>,
        preview: impl Into<String>,
    ) -> Self {
        Self {
            key: key.to_string(),
            icon,
            label: div().truncate().child(label.into()).into_any_element(),
            preview: preview.into(),
            body: None,
        }
    }

    pub(super) fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }

    /// As a line of the column, like the calls around it.
    pub(super) fn render(self, scene: &Scene, index: usize) -> Div {
        let folds = self.body.is_some();
        let open = folds && scene.transcript.opened(&self.key).unwrap_or(false);
        let preview =
            (!self.preview.is_empty()).then(|| tool::subtitle(self.preview.replace(char::is_whitespace, " "), false));
        let mut line = tool::header(SharedString::from(format!("note-{}", self.key)), open)
            .child(tool::row_icon(self.icon))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color::ink_muted())
                    .child(self.label),
            )
            .children(preview)
            .child(tool::end(None, None, None, None, folds.then(|| tool::chevron(open))));
        if folds {
            let (entity, key) = (scene.entity.clone(), self.key.clone());
            line = line.on_click(move |_, _, cx| {
                entity.update(cx, |transcript, cx| transcript.toggle(&key, open, index, cx));
            });
        }
        let body = self.body.filter(|_| open).map(|body| {
            div()
                .mt(px(4.))
                .mb(px(8.))
                .border_l_1()
                .border_color(color::edge())
                .px(px(12.))
                .py(px(4.))
                .text_size(text_px(14.))
                .child(body)
        });
        div().min_w_0().flex().flex_col().child(line).children(body)
    }
}

fn faint(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .child(text.into())
}

/// Text as it was written, in the code font, scrolling past a few hundred points.
fn verbatim(scene: &Scene, id: String, text: &str) -> impl IntoElement {
    let scroll = scene.transcript.scroll(&id);
    let shown = div()
        .id(SharedString::from(id))
        .max_h(px(240.))
        .overflow_y_scroll()
        .font_family(type_::code_font())
        .text_size(text_px(12.))
        .text_color(color::ink_muted())
        .child(crate::search::selectable("words", text.trim_end().to_string()));
    crate::wheel::inner(shown, &scroll)
}

fn worker_state(outcome: &str) -> &'static str {
    match outcome {
        "replied" => t("drift.task.state.replied"),
        "failed" => t("drift.task.state.failed"),
        "stopped" => t("drift.task.state.stopped"),
        _ => t("drift.task.state.interrupted"),
    }
}

/// How the user hears a changed instruction source named.
fn source(change: &InstructionChange) -> String {
    let named = match change.key.as_str() {
        "base" => "drift.instructions.source.base",
        "agent" => "drift.instructions.source.agent",
        "skills" => "drift.instructions.source.skills",
        "subagents" => "drift.instructions.source.subagents",
        "environment" => "drift.instructions.source.environment",
        "model" => "drift.instructions.source.model",
        "date" => "drift.instructions.source.date",
        "deferred" => "drift.instructions.source.deferred",
        "references" => "drift.instructions.source.references",
        _ => "",
    };
    if !named.is_empty() {
        return t(named).to_string();
    }
    match change.title.is_empty() {
        true => change.key.clone(),
        false => change.title.clone(),
    }
}

fn instructions(scene: &Scene, row: &PartRow, changes: &[InstructionChange]) -> Note {
    let preview: Vec<String> = changes.iter().map(source).collect();
    let body = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .children(changes.iter().enumerate().map(|(at, change)| {
            let said = match &change.text {
                Some(text) => verbatim(scene, format!("{}-{at}", row.id), text).into_any_element(),
                None => faint(t("drift.instructions.removed")).into_any_element(),
            };
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(faint(source(change)))
                .child(said)
        }));
    Note::new(
        &row.id,
        "icons/info.svg",
        t("drift.instructions.changed"),
        preview.join(", "),
    )
    .body(body)
}

fn process_exit(scene: &Scene, row: &PartRow, part: &Part) -> Option<Note> {
    let Part::ProcessExit {
        command,
        description,
        exit_code,
        output,
        log,
        restarted,
        ..
    } = part
    else {
        return None;
    };
    let label = match (restarted, exit_code) {
        (true, _) => t("drift.process.endedRestart").to_string(),
        (false, None) => t("drift.process.endedStopped").to_string(),
        (false, Some(code)) => t_with("drift.process.ended", &[("code", &code.to_string())]),
    };
    let (log, entity) = (PathBuf::from(log), scene.entity.clone());
    let open = div()
        .id(SharedString::from(format!("log-{}", row.id)))
        .text_size(text_px(12.))
        .text_color(color::accent().opacity(0.8))
        .cursor_pointer()
        .hover(|link| link.text_color(color::accent()))
        .on_click(move |_, _, cx| {
            entity.update(cx, |_, cx| cx.emit(TranscriptEvent::OpenLog(log.clone())));
        })
        .child(t("drift.shell.openFull"));
    let body = div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(faint(format!("$ {command}")).font_family(type_::code_font()))
        .when(!output.trim().is_empty(), |body| {
            body.child(verbatim(scene, format!("out-{}", row.id), output))
        })
        .child(open);
    Some(Note::new(&row.id, "icons/code.svg", label, description.clone()).body(body))
}

/// A note for a part that rides along on a prompt, or `None` for a part that is the prompt's own.
fn rider(scene: &Scene, row: &PartRow) -> Option<Note> {
    match &row.part {
        Part::TaskResult {
            description,
            outcome,
            text,
            ..
        } => {
            let label = match outcome.as_str() {
                "message" => t("drift.task.message").to_string(),
                ended => t_with("drift.task.result", &[("state", worker_state(ended))]),
            };
            let body = message::markdown(scene, &row.id, text);
            Some(Note::new(&row.id, "icons/layers.svg", label, description.clone()).body(body))
        }
        Part::ProcessExit { .. } => process_exit(scene, row, &row.part),
        Part::InstructionUpdate { changes, .. } => Some(instructions(scene, row, changes)),
        Part::Continuation { text } => {
            let body = div().text_color(color::ink_muted()).child(text.clone());
            Some(Note::new(&row.id, "icons/info.svg", t("drift.turn.resumed"), text.clone()).body(body))
        }
        Part::Context { plugin, text } => Some(Note::new(&row.id, "icons/plug.svg", plugin.clone(), text.clone())),
        _ => None,
    }
}

/// Which of the grouping settings covers what a prompt carries.
pub(super) fn kind(part: &Part) -> Option<Kind> {
    match part {
        Part::TaskResult { outcome, .. } if outcome == "message" => Some(Kind::Messages),
        Part::TaskResult { .. } => Some(Kind::Results),
        Part::ProcessExit { .. } => Some(Kind::Exits),
        Part::InstructionUpdate { .. } | Part::Continuation { .. } | Part::Context { .. } => Some(Kind::Notices),
        _ => None,
    }
}

/// Whether it tells of a subagent or a command that failed.
pub(super) fn failed(part: &Part) -> bool {
    match part {
        Part::TaskResult { outcome, .. } => outcome == "failed",
        Part::ProcessExit { exit_code, .. } => exit_code.is_some_and(|code| code != 0),
        _ => false,
    }
}

/// Parts that ride along on a prompt rather than being what it says.
pub(super) fn rides(part: &Part) -> bool {
    matches!(
        part,
        Part::TaskResult { .. }
            | Part::ProcessExit { .. }
            | Part::InstructionUpdate { .. }
            | Part::Continuation { .. }
            | Part::Context { .. }
            | Part::EffortUpdate { .. }
            | Part::Unknown { .. }
    )
}

/// The note for what rides along on the prompt at `index` in `row`.
pub(super) fn line(scene: &Scene, index: usize, row: &PartRow) -> Option<AnyElement> {
    Some(rider(scene, row)?.render(scene, index).into_any_element())
}

fn answered(items: &[Clarified]) -> (String, impl IntoElement) {
    let text = items
        .iter()
        .map(|item| format!("{}\n{}", item.question, item.answers.join(", ")))
        .collect::<Vec<_>>()
        .join("\n\n");
    let body = div().flex().flex_col().gap(px(12.)).children(items.iter().map(|item| {
        let answer = match item.answers.is_empty() {
            true => div()
                .text_color(color::ink_faint())
                .child(t("drift.question.unanswered")),
            false => div().text_color(color::ink()).child(item.answers.join(", ")),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(faint(item.question.clone()))
            .child(answer)
    }));
    (text, body)
}

/// A prompt no one typed as text, as a note in place of its bubble, with what Copy takes from it.
pub fn own(scene: &Scene, index: usize, message: &MessageWithParts) -> Option<(AnyElement, String)> {
    let own: Vec<&PartRow> = message.parts.iter().filter(|row| !rides(&row.part)).collect();
    let typed = message::text(message);
    let note = match own.as_slice() {
        [row] => match &row.part {
            Part::Clarification { items, .. } if !items.is_empty() => {
                let preview = items
                    .iter()
                    .flat_map(|item| item.answers.iter().cloned())
                    .collect::<Vec<_>>();
                let (text, body) = answered(items);
                let note = Note::new(
                    &row.id,
                    "icons/check.svg",
                    t("drift.question.answered"),
                    preview.join(", "),
                );
                Some((note.body(body), text))
            }
            _ => None,
        },
        _ => None,
    };
    let spawned = (scene.transcript.own_start(index) && !typed.trim().is_empty()).then(|| {
        let first = own.first().map_or(message.info.id.as_str(), |row| row.id.as_str());
        let body = div().text_color(color::ink_muted()).child(typed.clone());
        let note = Note::new(
            first,
            "icons/git-branch.svg",
            t("drift.chat.spawned.instruction"),
            typed.clone(),
        );
        (note.body(body), typed.clone())
    });
    let note = note
        .or(spawned)
        .or_else(|| nudged(&own))
        .or_else(|| command(&own, &typed));
    note.map(|(note, text)| {
        let note = note.render(scene, index).max_w(px(WIDEST));
        (message::on_the_right(note).into_any_element(), text)
    })
}

/// A prompt made only of the engine's nudges, which keep an orchestrator working toward the user's goal.
fn nudged(own: &[&PartRow]) -> Option<(Note, String)> {
    let texts: Vec<&str> = own
        .iter()
        .map(|row| match &row.part {
            Part::Nudge { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let first = own.first()?;
    let text = texts.join("\n\n");
    let body = div().text_color(color::ink_muted()).child(text.clone());
    let note = Note::new(
        &first.id,
        "icons/arrow-up-right.svg",
        t("drift.orchestrator.nudge"),
        text.clone(),
    );
    Some((note.body(body), text))
}

/// A prompt a slash command wrote: `/name` and its arguments, and open, what it sent when that is more.
fn command(own: &[&PartRow], typed: &str) -> Option<(Note, String)> {
    let (row, name, arguments) = own.iter().find_map(|row| match &row.part {
        Part::Command { name, arguments } => Some((row, name, arguments)),
        _ => None,
    })?;
    let text = format!("/{name} {arguments}").trim_end().to_string();
    let mut note = Note::new(&row.id, "icons/square-slash.svg", "", arguments.clone());
    note.label = div()
        .truncate()
        .font_family(type_::code_font())
        .font_weight(FontWeight::MEDIUM)
        .text_color(color::accent())
        .child(format!("/{name}"))
        .into_any_element();
    if !typed.trim().is_empty() && typed.trim() != text {
        note = note.body(div().text_color(color::ink_muted()).child(typed.trim().to_string()));
    }
    Some((note, text))
}

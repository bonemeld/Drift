//! A command's row opened: what ran and what it printed, each with its own copy button, a cut middle marked with a
//! way to the whole, and under them the notes Drift wrote for the model or how the command runs on in the background.

use drift_engine::background::{ProcessRecord, ProcessState};
use drift_types::session::PartRow;
use gpui_kit::{
    AnyElement, FontWeight, HighlightStyle, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledText, div, prelude::FluentBuilder as _, px, svg,
};

use super::body::clean;
use super::{Scene, TranscriptEvent};
use crate::attach::size_label;
use crate::design::{color, control, motion, type_};
use crate::i18n::{t, t_with};
use crate::tools::Call;

/// The command's pane grows to this before it scrolls.
const COMMAND_HEIGHT: f32 = 112.;
/// The output's pane grows to this before it scrolls.
const OUTPUT_HEIGHT: f32 = 240.;
/// An output pane scrolled to within this of its end keeps following what the command prints.
const FOLLOW_SLOP: f32 = 2.;
/// The hover groups that show each pane's copy button.
const COMMAND_GROUP: &str = "shell-command";
const OUTPUT_GROUP: &str = "shell-output";

pub(super) fn body(scene: &Scene, row: &PartRow, call: &Call) -> AnyElement {
    let meta = call.meta;
    let notes = meta.and_then(|meta| meta.notes.as_deref()).unwrap_or_default();
    let (output, notes) = split_notes(call.output(), notes);
    let cleaned = clean(output);
    let printed = cleaned.trim_end().trim_start_matches('\n');
    let printed = (!printed.trim().is_empty()).then_some(printed);
    let command = call.text("command");
    let file = meta.and_then(|meta| meta.output_file.as_deref());
    let after: Vec<AnyElement> = match meta.and_then(|meta| meta.process_id.as_deref()) {
        Some(id) => vec![process_status(scene, id)],
        None => notes.into_iter().map(note).collect(),
    };
    let panes = (!command.is_empty() || printed.is_some()).then(|| {
        div()
            .min_w_0()
            .overflow_hidden()
            .rounded(px(6.))
            .border_1()
            .border_color(color::edge())
            .font_family(type_::CODE_FONT)
            .text_size(px(12.))
            .line_height(px(18.))
            .children((!command.is_empty()).then(|| command_pane(scene, row, command, printed.is_some())))
            .children(printed.map(|printed| output_pane(scene, row, printed, file)))
    });

    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .min_w_0()
        .children(panes)
        .children(after)
        .into_any_element()
}

/// `$ command`, the prompt in the accent; the pane sets itself off from the output under it.
fn command_pane(scene: &Scene, row: &PartRow, command: &str, above_output: bool) -> AnyElement {
    let text = format!("$ {command}");
    let prompt = HighlightStyle {
        color: Some(color::accent()),
        ..Default::default()
    };
    let said = HighlightStyle {
        color: Some(color::ink()),
        font_weight: Some(FontWeight::MEDIUM),
        ..Default::default()
    };
    let shown = StyledText::new(text.clone()).with_highlights([(0..2, prompt), (2..text.len(), said)]);
    let key = format!("copy-command-{}", row.id);

    div()
        .relative()
        .group(COMMAND_GROUP)
        .when(above_output, |pane| {
            pane.border_b_1()
                .border_color(color::edge())
                .bg(color::raised().opacity(0.3))
        })
        .child(
            div()
                .id(SharedString::from(format!("command-{}", row.id)))
                .max_h(px(COMMAND_HEIGHT))
                .overflow_y_scroll()
                .p(px(12.))
                .pr(px(40.))
                .child(shown),
        )
        .child(copy_button(
            scene,
            key,
            command.to_string(),
            "drift.shell.copyCommand",
            COMMAND_GROUP,
        ))
        .into_any_element()
}

/// What the command printed, kept scrolled to its end while it is there, so new lines stay in view.
fn output_pane(scene: &Scene, row: &PartRow, printed: &str, file: Option<&str>) -> AnyElement {
    let scroll = scene.transcript.scroll(&row.id);
    let (max, offset) = (scroll.max_offset().y, -scroll.offset().y);
    if max - offset <= px(FOLLOW_SLOP) {
        scroll.scroll_to_bottom();
    }
    let shown = match split_omitted(printed) {
        Some((head, omitted, tail)) => vec![
            div().child(head.to_string()).into_any_element(),
            omitted_rule(scene, row, omitted, file),
            div().child(tail.to_string()).into_any_element(),
        ],
        None => vec![div().child(printed.to_string()).into_any_element()],
    };
    let key = format!("copy-output-{}", row.id);

    div()
        .relative()
        .group(OUTPUT_GROUP)
        .child(
            div()
                .id(SharedString::from(format!("output-{}", row.id)))
                .track_scroll(&scroll)
                .max_h(px(OUTPUT_HEIGHT))
                .overflow_y_scroll()
                .p(px(12.))
                .pr(px(40.))
                .text_color(color::ink_muted())
                .children(shown),
        )
        .child(copy_button(
            scene,
            key,
            printed.to_string(),
            "drift.shell.copyOutput",
            OUTPUT_GROUP,
        ))
        .into_any_element()
}

/// Where the engine cut a long output's middle out: how much, and a way to the file holding all of it.
fn omitted_rule(scene: &Scene, row: &PartRow, omitted: usize, file: Option<&str>) -> AnyElement {
    let rule = || div().h(px(1.)).flex_1().bg(color::edge());
    let open = file.map(|file| {
        let (entity, path) = (scene.entity.clone(), file.to_string());
        let link = div()
            .id(SharedString::from(format!("whole-{}", row.id)))
            .flex_shrink_0()
            .cursor_pointer()
            .text_color(color::accent())
            .hover(|link| link.underline())
            .child(t("drift.shell.openFull"))
            .on_click(move |_, _, cx| {
                let event = TranscriptEvent::OpenFile {
                    path: path.clone(),
                    line: None,
                };
                entity.update(cx, |_, cx| cx.emit(event));
            });
        control::hinted(link, file.to_string())
    });

    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .my(px(8.))
        .text_color(color::ink_faint())
        .child(rule())
        .child(
            div()
                .flex_shrink_0()
                .child(t_with("drift.shell.omitted", &[("size", &size_label(omitted))])),
        )
        .children(open)
        .child(rule())
        .into_any_element()
}

/// A pane's copy button in its corner, shown while the pointer is on the pane; a check for a moment once it copied.
fn copy_button(scene: &Scene, key: String, text: String, hint: &'static str, group: &'static str) -> AnyElement {
    let copied = scene.transcript.flashing(&key);
    let icon = match copied {
        true => "icons/check.svg",
        false => "icons/copy.svg",
    };
    let entity = scene.entity.clone();
    let button = div()
        .id(SharedString::from(key.clone()))
        .absolute()
        .top(px(4.))
        .right(px(4.))
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .when(!copied, |button| {
            button.invisible().group_hover(group, |button| button.visible())
        })
        .child(svg().path(icon).size(px(14.)).text_color(color::ink_faint()))
        .on_click(move |_, _, cx| {
            entity.update(cx, |transcript, cx| transcript.copy(key.clone(), text.clone(), cx));
        });
    control::hinted(button, t(hint)).into_any_element()
}

/// A note Drift wrote for the model under the command, such as its exit code.
fn note(text: &str) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(6.))
        .px(px(4.))
        .text_size(px(12.))
        .text_color(color::ink_faint())
        .child(
            svg()
                .path("icons/info.svg")
                .mt(px(2.))
                .size(px(12.))
                .flex_shrink_0()
                .text_color(color::ink_faint()),
        )
        .child(div().min_w_0().child(text.to_string()))
        .into_any_element()
}

/// How a command that went on in the background is now: its state and time, its newest line, Open and Stop.
fn process_status(scene: &Scene, id: &str) -> AnyElement {
    let line = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .px(px(4.))
        .text_size(px(12.))
        .text_color(color::ink_faint());
    let Some(process) = scene.transcript.process(id) else {
        return line.child(t("drift.process.gone")).into_any_element();
    };
    let running = process.state == ProcessState::Running;
    let dot = div().size(px(6.)).flex_shrink_0().rounded_full().bg(tone(process));
    let dot = match running {
        true => motion::breathe(dot, SharedString::from(format!("process-{id}"))).into_any_element(),
        false => dot.into_any_element(),
    };
    let span = process_span(process.ended_at.unwrap_or(scene.now) - process.started_at);
    let newest = process.last_line.as_deref().filter(|_| running).map(|newest| {
        div()
            .min_w_0()
            .truncate()
            .font_family(type_::CODE_FONT)
            .text_color(color::accent().opacity(0.8))
            .child(newest.to_string())
    });
    let open = process.url.clone().map(|url| {
        let link = div()
            .id(SharedString::from(format!("process-open-{id}")))
            .flex_shrink_0()
            .cursor_pointer()
            .text_color(color::accent().opacity(0.8))
            .hover(|link| link.underline())
            .child(t("drift.process.open"))
            .on_click({
                let url = url.clone();
                move |_, _, cx| cx.open_url(&url)
            });
        control::hinted(link, url)
    });
    let entity = scene.entity.clone();
    let stopping = id.to_string();
    let stop = running.then(|| {
        let button = div()
            .id(SharedString::from(format!("process-stop-{id}")))
            .flex_shrink_0()
            .rounded(px(6.))
            .border_1()
            .border_color(color::edge())
            .px(px(8.))
            .cursor_pointer()
            .hover(|button| {
                button
                    .border_color(color::danger().opacity(0.5))
                    .text_color(color::danger())
            })
            .child(t("drift.task.stop"))
            .on_click(move |_, _, cx| {
                entity.update(cx, |_, cx| cx.emit(TranscriptEvent::StopProcess(stopping.clone())));
            });
        control::hinted(button, t("drift.process.stopHint"))
    });

    line.child(dot)
        .child(
            div()
                .flex_shrink_0()
                .text_color(color::ink_muted())
                .child(t("drift.process.title")),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(format!("{} · {span}", state_label(process))),
        )
        .children(newest)
        .child(div().flex_1())
        .children(open)
        .children(stop)
        .into_any_element()
}

fn tone(process: &ProcessRecord) -> gpui_kit::Hsla {
    match (process.state, process.exit_code) {
        (ProcessState::Running, _) => color::accent(),
        (ProcessState::Stopped, _) => color::ink_faint(),
        (_, Some(0)) => color::ok(),
        _ => color::danger(),
    }
}

fn state_label(process: &ProcessRecord) -> String {
    match process.state {
        ProcessState::Running => t("drift.process.running").to_string(),
        ProcessState::Stopped => t("drift.process.stopped").to_string(),
        _ => t_with(
            "drift.process.exited",
            &[("code", &process.exit_code.unwrap_or(-1).to_string())],
        ),
    }
}

/// How long a process has run, as words.
fn process_span(ms: i64) -> String {
    let seconds = (ms / 1000).max(0);
    match seconds {
        ..60 => t_with("drift.process.span.seconds", &[("seconds", &seconds.to_string())]),
        60..3600 => t_with(
            "drift.process.span.minutes",
            &[
                ("minutes", &(seconds / 60).to_string()),
                ("seconds", &(seconds % 60).to_string()),
            ],
        ),
        _ => t_with(
            "drift.process.span.hours",
            &[
                ("hours", &(seconds / 3600).to_string()),
                ("minutes", &(seconds / 60 % 60).to_string()),
            ],
        ),
    }
}

/// A shell call's time limit and whether it ran out, while it runs or once it did.
pub(super) fn limit(call: &Call) -> Option<(i64, bool)> {
    let meta = call.meta.filter(|_| call.name == "bash")?;
    let limit = meta.shell_timeout_ms.flatten().filter(|ms| *ms > 0)?;
    let timed_out = meta.timed_out == Some(true);
    (timed_out || call.active()).then_some((limit as i64, timed_out))
}

/// The limit a running command has, or that it ran out of, in the row's header.
pub(super) fn limit_status(call: &Call) -> Option<AnyElement> {
    let (limit, timed_out) = limit(call)?;
    let duration = match limit {
        ms if ms % 60_000 == 0 => format!("{}m", ms / 60_000),
        ms if ms % 1000 == 0 => format!("{}s", ms / 1000),
        ms => format!("{ms}ms"),
    };
    let (key, tone) = match timed_out {
        true => ("drift.shell.timeout.expired", color::danger()),
        false => ("drift.shell.timeout.limit", color::ink_faint()),
    };
    Some(
        div()
            .flex_shrink_0()
            .font_family(type_::CODE_FONT)
            .text_size(px(12.))
            .text_color(tone)
            .child(t_with(key, &[("duration", &duration)]))
            .into_any_element(),
    )
}

/// The output without the notes Drift appended to it, and those notes, which show under the output instead.
fn split_notes<'a>(output: &'a str, notes: &'a [String]) -> (&'a str, Vec<&'a str>) {
    let mut rest = output;
    let mut shown = Vec::new();
    for note in notes.iter().rev() {
        rest = match rest.strip_suffix(note.as_str()) {
            Some("") => "",
            Some(before) => match before.strip_suffix("\n\n") {
                Some(before) => before,
                None => break,
            },
            None => break,
        };
        shown.insert(0, note.as_str());
    }
    (rest, shown)
}

/// The output either side of the line the engine puts where it cut a long output's middle out, and how much it cut.
fn split_omitted(text: &str) -> Option<(&str, usize, &str)> {
    let words = text.find(" bytes omitted; ")?;
    let start = text[..words].rfind("\n\n... ")?;
    let omitted = text[start + 6..words].parse().ok()?;
    let after = &text[words..];
    let close = after.find(" ...\n\n")?;
    if after[..close].contains('\n') {
        return None;
    }
    Some((&text[..start], omitted, &after[close + 6..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_come_off_the_end() {
        let notes = vec!["exit code 1".to_string()];
        assert_eq!(
            split_notes("boom\n\nexit code 1", &notes),
            ("boom", vec!["exit code 1"])
        );
        assert_eq!(split_notes("exit code 1", &notes), ("", vec!["exit code 1"]));
        assert_eq!(split_notes("boom exit code 1", &notes), ("boom exit code 1", vec![]));
    }

    #[test]
    fn a_cut_middle_splits_the_output() {
        let text = "head\n\n... 2048 bytes omitted; the whole output is in out.txt ...\n\ntail";
        assert_eq!(split_omitted(text), Some(("head", 2048, "tail")));
        assert_eq!(split_omitted("plain output"), None);
    }
}

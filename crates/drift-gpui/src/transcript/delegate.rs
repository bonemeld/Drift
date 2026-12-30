//! A subagent's row: the `task` or `spawn_thread` call that started it, with three dots circling while it works,
//! its agent and how far it has got, and a click that opens its own conversation.

use drift_types::session::{Part, PartRow, ToolStatus};
use drift_types::task::{Mode, TaskRecord, TaskState};
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, svg,
};

use super::groups::At;
use super::tool::{chevron, elapsed, end, header, title, waiting_dot};
use super::{Scene, TranscriptEvent, body};
use crate::design::{Cut as _, color, control, icon_px, motion, px, slim, text_px};
use crate::i18n::{t, t_with};
use crate::tools::{Call, agent_label};

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Queued,
    Running,
    Completed,
    Failed,
}

/// A call that ran a worker or is starting one; not one the engine refused before it made one.
fn delegates(call: &Call) -> bool {
    matches!(call.name, "task" | "spawn_thread")
        && (!matches!(call.status, ToolStatus::Error | ToolStatus::Denied) || child_of_call(call).is_some())
}

fn child_of_call<'a>(call: &Call<'a>) -> Option<&'a str> {
    call.meta?.session_id.as_deref().filter(|id| !id.is_empty())
}

/// The engine's record of the worker this call started: by the call, or by the task it names.
fn record<'a>(scene: &'a Scene, row: &PartRow, call: &Call) -> Option<&'a TaskRecord> {
    let Part::ToolCall { call_id, .. } = &row.part else {
        return None;
    };
    let named = call
        .meta
        .and_then(|meta| meta.task_id.as_deref())
        .or_else(|| call.input["task_id"].as_str());
    let tasks = &scene.transcript.tasks;
    tasks
        .iter()
        .find(|task| task.call_id == *call_id)
        .or_else(|| tasks.iter().find(|task| Some(task.id.as_str()) == named))
}

fn status(call: &Call, task: Option<&TaskRecord>, background: bool) -> Status {
    if matches!(call.status, ToolStatus::Error | ToolStatus::Denied) {
        return Status::Failed;
    }
    if let Some(task) = task {
        return match task.state {
            TaskState::Queued => Status::Queued,
            TaskState::Running | TaskState::Waiting => Status::Running,
            TaskState::Replied => Status::Completed,
            _ => Status::Failed,
        };
    }
    // A background call ends at launch; without the record its worker is taken to be at work still.
    match call.status == ToolStatus::Done && !background {
        true => Status::Completed,
        false => Status::Running,
    }
}

/// Whether the worker this call started is still at it, which the call itself may not be.
pub fn at_work(scene: &Scene, row: &PartRow, call: &Call) -> bool {
    let record = record(scene, row, call).filter(|_| call.name == "task");
    record.is_some_and(|task| matches!(status(call, Some(task), true), Status::Queued | Status::Running))
}

/// "general · 4 tools · Read", "Queued", or the agent alone once it stops. A phone's line is for its title, so there
/// only that it is queued.
fn details(call: &Call, task: Option<&TaskRecord>, status: Status, scene: &Scene, child: Option<&str>) -> String {
    if slim() {
        return match status {
            Status::Queued => t("drift.task.queued").to_string(),
            _ => String::new(),
        };
    }
    let agent = match call.input["subagent_type"].as_str() {
        Some(agent) if !agent.trim().is_empty() => Some(agent_label(agent.trim())),
        _ => task.map(|task| agent_label(&task.agent)),
    };
    let progress = match status {
        Status::Queued => Some(t("drift.task.queued").to_string()),
        Status::Running => child
            .and_then(|child| scene.transcript.activity.get(child))
            .map(|activity| {
                let key = match activity.tools {
                    1 => "drift.count.tool.one",
                    _ => "drift.count.tool.other",
                };
                let count = t_with(key, &[("count", &activity.tools.to_string())]);
                match &activity.current {
                    Some(current) => format!("{count} \u{b7} {current}"),
                    None => count,
                }
            }),
        _ => None,
    };
    [agent, progress]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

/// A subagent's row in place of its call's, or `None` for a call that started no worker.
pub fn row(scene: &Scene, at: At, row: &PartRow, call: &Call) -> Option<AnyElement> {
    if !delegates(call) {
        return None;
    }
    let task = record(scene, row, call);
    let child = child_of_call(call).or(task.map(|task| task.session_id.as_str()));
    let background = task.map_or_else(
        || {
            call.input["run_in_background"] == true
                || call.meta.and_then(|meta| meta.mode.as_deref()) == Some("background")
        },
        |task| task.mode == Mode::Background,
    );
    let status = match call.name {
        "spawn_thread" if call.status == ToolStatus::Done => Status::Completed,
        _ => status(call, task, background),
    };
    let waiting = scene.transcript.awaits(&row.part);
    let active = status == Status::Running && !waiting;
    let dot = match status {
        Status::Running => color::accent(),
        Status::Failed => color::danger(),
        Status::Queued | Status::Completed => color::ink_faint(),
    };
    let label = call.label();
    let heading = match call.input["description"].as_str() {
        Some(description) if !description.trim().is_empty() => description.trim().to_string(),
        _ => label.title.clone(),
    };
    let said = details(call, task, status, scene, child);
    let took = match task.filter(|task| task.mode == Mode::Background) {
        Some(task) => Some(task.finished_at.unwrap_or(scene.now) - task.created_at),
        None => elapsed(call, scene.now),
    };
    let moving = super::tool_move::button(scene, row, call, task, &heading);
    // Where it can be brought to the front, that says it is in the background.
    let mark = (background && !(slim() && moving.is_some())).then(|| {
        let layers = div()
            .id(SharedString::from(format!("background-{}", row.id)))
            .flex_shrink_0()
            .child(
                svg()
                    .path("icons/layers.svg")
                    .size(icon_px(14.))
                    .text_color(color::accent().opacity(0.8)),
            );
        control::hinted(layers, t("drift.task.background"))
    });
    let detail = (!said.is_empty()).then(|| {
        let mut detail = div().min_w_0().truncate();
        // It gives way before the title does.
        detail.style().flex_shrink = Some(1000.);
        detail.text_size(text_px(12.)).text_color(color::ink_faint()).cut(said)
    });

    let open = child.is_none() && scene.transcript.opened(&row.id).unwrap_or(false);
    let entity = scene.entity.clone();
    let (key, opens) = (row.id.clone(), child.map(str::to_string));
    let head = header(SharedString::from(format!("call-{}", row.id)), open)
        .on_click(move |_, _, cx| match &opens {
            Some(child) => entity.update(cx, |_, cx| cx.emit(TranscriptEvent::OpenSession(child.clone()))),
            None => entity.update(cx, |transcript, cx| transcript.toggle(&key, open, at.message, cx)),
        })
        .map(|head| match (child, call.name) {
            (None, _) => head,
            (_, "spawn_thread") => control::hinted(head, t("drift.thread.openSpawned")),
            _ => control::hinted(head, t("drift.thread.openSubagent")),
        })
        .children(waiting.then(|| waiting_dot(&row.id)))
        .child(motion::orbit(
            SharedString::from(format!("orbit-{}", row.id)),
            dot,
            active,
        ))
        .child(title(&row.id, heading, active, false))
        .children(mark)
        .children(detail)
        .child(end(None, moving, None, took, child.is_none().then(|| chevron(open))));
    let inside = open.then(|| body::render(scene, row, call)).flatten();
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .min_w_0()
            .child(head)
            .children(inside)
            .into_any_element(),
    )
}

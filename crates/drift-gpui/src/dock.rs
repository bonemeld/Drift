//! The docks over the composer: the conversation's todo list, and its background work (subagents launched in the
//! background and commands it started), each folded to one line until opened.

use std::collections::HashMap;
use std::time::Duration;

use drift_engine::api::fronts::FrontBody;
use drift_engine::background::{ProcessRecord, ProcessState};
use drift_engine::session::tasks::{Mode, TaskRecord, TaskState};
use drift_types::session::{Todo, TodoStatus};
use gpui_kit::{
    AnyElement, Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, Task, div, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, motion, px, text_px, type_};
use crate::i18n::{t, t_with};
use crate::transcript::COLUMN;

/// How often an open process row reads its output again while the process runs.
const OUTPUT_POLL: Duration = Duration::from_secs(1);
/// A process row's output grows to this before it scrolls.
const OUTPUT_HEIGHT: f32 = 240.;

/// What the docks have open, for the conversation they show; another conversation's start folded.
#[derive(Default)]
pub struct Docks {
    session: Option<String>,
    todos_open: bool,
    work_open: bool,
    history_open: bool,
    /// Process rows opened for their output, with what each printed last.
    outputs: HashMap<String, String>,
    poll: Option<Task<()>>,
}

fn active(state: TaskState) -> bool {
    matches!(state, TaskState::Queued | TaskState::Running | TaskState::Waiting)
}

/// Delivered results, the rank the dock folds away as history.
const HISTORY: u8 = 3;

/// Running work first, then work waiting on a command or for a slot, then results still owed, then history.
fn rank(task: &TaskRecord) -> u8 {
    match task.state {
        TaskState::Running => 0,
        TaskState::Queued | TaskState::Waiting => 1,
        _ if !task.delivered => 2,
        _ => HISTORY,
    }
}

/// Background workers worth showing, in dock order: all of them while any is still going or owed.
pub fn dock_tasks(tasks: &[TaskRecord]) -> Vec<TaskRecord> {
    let mut background: Vec<TaskRecord> = tasks
        .iter()
        .filter(|task| task.mode == Mode::Background)
        .cloned()
        .collect();
    if !background.iter().any(|task| active(task.state) || !task.delivered) {
        return Vec::new();
    }
    // Within a rank, live work in launch order and history newest first.
    background.sort_by(|a, b| {
        let age = match rank(a) {
            HISTORY => b.created_at.cmp(&a.created_at),
            _ => a.created_at.cmp(&b.created_at),
        };
        rank(a).cmp(&rank(b)).then(age).then_with(|| a.id.cmp(&b.id))
    });
    background
}

/// A conversation's processes worth showing, newest first: all of them while any still runs.
pub fn dock_processes(processes: &[ProcessRecord]) -> Vec<ProcessRecord> {
    if !processes.iter().any(|process| process.state == ProcessState::Running) {
        return Vec::new();
    }
    let mut all = processes.to_vec();
    all.sort_by_key(|process| std::cmp::Reverse(process.started_at));
    all
}

pub fn process_tone(process: &ProcessRecord) -> Hsla {
    match (process.state, process.exit_code) {
        (ProcessState::Running, _) => color::accent(),
        (ProcessState::Stopped, _) => color::ink_faint(),
        (_, Some(0)) => color::ok(),
        _ => color::danger(),
    }
}

pub fn process_state(process: &ProcessRecord) -> String {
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
pub fn process_span(ms: i64) -> String {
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

fn task_state(state: TaskState) -> &'static str {
    t(match state {
        TaskState::Queued => "drift.task.state.queued",
        TaskState::Running => "drift.task.state.running",
        TaskState::Waiting => "drift.task.state.waiting",
        TaskState::Replied => "drift.task.state.replied",
        TaskState::Failed => "drift.task.state.failed",
        TaskState::Stopped => "drift.task.state.stopped",
        TaskState::Interrupted => "drift.task.state.interrupted",
    })
}

/// The dot before a row: filled by how it ended, ringed while it waits, breathing while it runs.
fn dot(id: String, fill: Option<Hsla>, ring: Option<Hsla>, breathing: bool) -> AnyElement {
    let dot = div()
        .size(px(8.))
        .flex_shrink_0()
        .rounded_full()
        .when_some(fill, |dot, fill| dot.bg(fill))
        .when_some(ring, |dot, ring| dot.border_1().border_color(ring));
    match breathing {
        true => motion::breathe(dot, SharedString::from(id)).into_any_element(),
        false => dot.into_any_element(),
    }
}

fn task_dot(task: &TaskRecord) -> AnyElement {
    let id = format!("task-dot-{}", task.id);
    match task.state {
        TaskState::Queued => dot(id, None, Some(color::edge_strong()), false),
        TaskState::Waiting => dot(id, None, Some(color::accent()), false),
        TaskState::Running => dot(id, Some(color::accent()), None, true),
        TaskState::Replied => dot(id, Some(color::ok()), None, false),
        TaskState::Failed => dot(id, Some(color::danger()), None, false),
        TaskState::Stopped => dot(id, Some(color::ink_faint()), None, false),
        TaskState::Interrupted => dot(id, Some(color::warn()), None, false),
    }
}

fn chevron(open: bool) -> impl IntoElement {
    let path = match open {
        true => "icons/chevron-down.svg",
        false => "icons/chevron-right.svg",
    };
    svg()
        .path(path)
        .size(icon_px(12.))
        .flex_shrink_0()
        .text_color(color::ink_faint())
}

/// How far a tucked card reaches behind the one below it.
pub const TUCK: f32 = 18.;

/// Sets `card` over the composer: apart from what is below it, or tucked behind that.
pub fn stacked<E: Styled>(card: E, separate: bool) -> E {
    match separate {
        true => card.mb(px(8.)),
        false => card.mb(px(-TUCK)).pb(px(TUCK)),
    }
}

fn card(separate: bool) -> Div {
    stacked(div(), separate)
        .w_full()
        .max_w(px(COLUMN))
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::edge())
        .bg(color::surface())
        .text_size(text_px(14.))
}

fn header(id: &'static str, open: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(6.))
        .min_w_0()
        .overflow_hidden()
        .cursor_pointer()
        .text_color(color::ink_muted())
        .child(chevron(open))
}

fn preview(text: Option<String>) -> Option<Div> {
    text.map(|text| {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(color::ink_faint())
            .child(text)
    })
}

/// A small outlined button in a row, tinted by what it does on hover.
fn row_button(id: String, label: &'static str, hint: &'static str, danger: bool) -> Stateful<Div> {
    let button = div()
        .id(SharedString::from(id))
        .flex_shrink_0()
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::edge())
        .px(px(8.))
        .cursor_pointer()
        .hover(move |button| match danger {
            true => button
                .border_color(color::danger().opacity(0.5))
                .text_color(color::danger()),
            false => button
                .border_color(color::accent().opacity(0.5))
                .text_color(color::ink()),
        })
        .child(label);
    control::hinted(button, hint)
}

fn todo_mark(todo: &Todo) -> AnyElement {
    let mark = div()
        .mt(px(1.))
        .size(px(14.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1();
    match todo.status {
        TodoStatus::Completed => mark.border_color(color::edge_strong()).child(
            svg()
                .path("icons/check.svg")
                .size(icon_px(10.))
                .text_color(color::ink_faint()),
        ),
        TodoStatus::Cancelled => mark
            .border_color(color::edge_strong())
            .child(div().w(px(6.)).h(px(1.)).bg(color::ink_faint())),
        TodoStatus::InProgress => mark
            .border_color(color::accent().opacity(0.6))
            .bg(color::accent().opacity(0.1))
            .child(div().size(px(6.)).rounded_full().bg(color::accent())),
        TodoStatus::Pending => mark.border_color(color::edge()),
    }
    .into_any_element()
}

fn todo_row(todo: &Todo) -> AnyElement {
    let done = matches!(todo.status, TodoStatus::Completed | TodoStatus::Cancelled);
    let ink = match todo.status {
        TodoStatus::InProgress => color::ink(),
        TodoStatus::Pending => color::ink_muted(),
        _ => color::ink_faint(),
    };
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .rounded(corner_px(6.))
        .px(px(8.))
        .py(px(4.))
        .text_size(text_px(12.))
        .text_color(ink)
        .when(todo.status == TodoStatus::InProgress, |row| {
            row.bg(color::accent().opacity(0.05))
        })
        .child(todo_mark(todo))
        .child(
            div()
                .min_w_0()
                .when(done, |text| text.line_through())
                .child(todo.content.clone()),
        )
        .into_any_element()
}

impl Shell {
    /// `--stage docks`: a todo list and background work under the open conversation, both docks open, one process
    /// row showing its output.
    #[cfg(feature = "snapshot")]
    pub fn stage_docks(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.open_session(cx) else {
            return;
        };
        let now = crate::clock::now_ms();
        let todos = serde_json::json!([
            { "content": "Read the web task dock", "status": "completed" },
            { "content": "Draw the docks natively", "status": "in_progress" },
            { "content": "Snapshot them", "status": "pending" },
        ]);
        let task = |id: &str, state: &str, delivered: bool, description: &str| {
            serde_json::json!({
                "type": "task.updated", "task": { "id": id, "parentSessionId": session, "sessionId": id,
                "callId": id, "description": description, "agent": "explore", "mode": "background",
                "reason": "requested", "state": state, "delivered": delivered, "held": false, "createdAt": now }
            })
        };
        let process = |id: &str, state: &str, description: &str, command: &str, exit: Option<i32>| {
            serde_json::json!({
                "type": "process.updated", "process": { "id": id, "sessionId": session, "command": command,
                "description": description, "state": state, "exitCode": exit, "startedAt": now - 95_000,
                "lastLine": "VITE ready in 412 ms", "url": "http://localhost:5173", "log": "" }
            })
        };
        let events = [
            serde_json::json!({ "type": "todo.updated", "sessionId": session, "todos": todos }),
            task("w1", "running", false, "Map the review panel"),
            task("w2", "queued", false, "Read the browser pane"),
            task("w3", "replied", true, "List the previews"),
            process("p1", "running", "dev server", "bun run dev", None),
            process("p2", "exited", "type check", "bun run typecheck", Some(0)),
        ];
        for event in events {
            let event = serde_json::from_value(event).expect("a staged event");
            self.work.apply(&event);
        }
        self.running.insert(session.clone());
        self.follow_docks(Some(&session));
        self.docks.todos_open = true;
        self.docks.work_open = true;
        self.docks.history_open = true;
        let output = "$ vite\n\n  VITE v6.0.0  ready in 412 ms\n\n  Local:   http://localhost:5173/\n";
        self.docks.outputs.insert("p1".into(), output.into());
        cx.notify();
    }

    /// Folds the docks again when another conversation opens.
    fn follow_docks(&mut self, session: Option<&str>) {
        if self.docks.session.as_deref() != session {
            self.docks = Docks {
                session: session.map(str::to_string),
                ..Docks::default()
            };
        }
    }

    /// The docks over the composer for the open conversation, todo list first.
    pub fn docks(&mut self, session: Option<&str>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.follow_docks(session);
        let Some(session) = session else {
            return Vec::new();
        };
        let shown = self.prefs.cards.clone();
        let todos = shown.todos.then(|| self.todo_dock(session, cx)).flatten();
        let work = shown.tasks.then(|| self.work_dock(session, cx)).flatten();
        todos.into_iter().chain(work).collect()
    }

    fn todo_dock(&self, session: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let todos = self.work.todos(session);
        let total = todos.len();
        let remaining = todos
            .iter()
            .filter(|todo| matches!(todo.status, TodoStatus::Pending | TodoStatus::InProgress))
            .count();
        if remaining == 0 {
            return None;
        }
        let open = self.docks.todos_open;
        let current = todos
            .iter()
            .find(|todo| todo.status == TodoStatus::InProgress)
            .map(|todo| todo.content.clone());
        let progress = t_with(
            "session.todo.progress",
            &[
                ("done", &(total - remaining).to_string()),
                ("total", &total.to_string()),
            ],
        );
        let header = header("todo-dock", open)
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.docks.todos_open = !shell.docks.todos_open;
                cx.notify();
            }))
            .child(
                div()
                    .flex_shrink_0()
                    .child(format!("{} · {progress}", t("session.todo.title"))),
            )
            .children(preview(current));
        let card = card(self.prefs.cards.separate).child(header).when(open, |card| {
            card.child(
                div()
                    .border_t_1()
                    .border_color(color::edge())
                    .p(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(todos.iter().map(todo_row)),
            )
        });
        Some(card.into_any_element())
    }

    fn work_dock(&mut self, session: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tasks = dock_tasks(self.work.tasks(session));
        let processes = dock_processes(self.work.processes(session));
        let separate = self.prefs.cards.separate;
        let total = tasks.len() + processes.len();
        if total == 0 {
            return None;
        }
        let (live, history): (Vec<_>, Vec<_>) = tasks.iter().partition(|task| active(task.state) || !task.delivered);
        let (running, ended): (Vec<_>, Vec<_>) = processes
            .iter()
            .partition(|process| process.state == ProcessState::Running);
        let finished = tasks.iter().filter(|task| !active(task.state)).count() + ended.len();
        let current = tasks
            .iter()
            .find(|task| task.state == TaskState::Running)
            .map(|task| task.description.clone())
            .or_else(|| running.first().map(|process| process.description.clone()))
            .or_else(|| {
                tasks
                    .iter()
                    .find(|task| active(task.state))
                    .map(|task| task.description.clone())
            });
        let open = self.docks.work_open;
        let progress = t_with(
            "drift.task.progress",
            &[("done", &finished.to_string()), ("total", &total.to_string())],
        );
        let header = header("work-dock", open)
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.docks.work_open = !shell.docks.work_open;
                cx.notify();
            }))
            .child(
                div()
                    .flex_shrink_0()
                    .child(format!("{} · {progress}", t("drift.task.title"))),
            )
            .children(preview(current.filter(|_| !open)));
        if !open {
            return Some(card(separate).child(header).into_any_element());
        }
        let mut rows: Vec<AnyElement> = running.iter().map(|process| self.process_row(process, cx)).collect();
        rows.extend(live.iter().map(|task| self.task_row(task, cx)));
        let mut past: Vec<AnyElement> = ended.iter().map(|process| self.process_row(process, cx)).collect();
        past.extend(history.iter().map(|task| self.task_row(task, cx)));
        let body = div()
            .border_t_1()
            .border_color(color::edge())
            .child(
                div()
                    .id("work-dock-rows")
                    .max_h(px(192.))
                    .overflow_y_scroll()
                    .p(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(rows),
            )
            .when(!past.is_empty(), |body| body.child(self.history(past, cx)));
        Some(card(separate).child(header).child(body).into_any_element())
    }

    /// Ended work, folded by default and scrolled on its own so it never pushes live work out of view.
    fn history(&self, rows: Vec<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let open = self.docks.history_open;
        let count = rows.len();
        let header = header("work-dock-history", open)
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.docks.history_open = !shell.docks.history_open;
                cx.notify();
            }))
            .child(format!("{} · {count}", t("drift.task.finished")));
        div()
            .border_t_1()
            .border_color(color::edge())
            .child(header)
            .when(open, |history| {
                history.child(
                    div()
                        .id("work-dock-history-rows")
                        .max_h(px(128.))
                        .overflow_y_scroll()
                        .px(px(8.))
                        .pb(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(rows),
                )
            })
            .into_any_element()
    }

    fn task_row(&self, task: &TaskRecord, cx: &mut Context<Self>) -> AnyElement {
        let activity = (task.state == TaskState::Running)
            .then(|| self.work.activity(&task.session_id))
            .flatten();
        let mut said = format!(" · @{} · {}", task.agent, task_state(task.state));
        if task.reason == "user" {
            said.push_str(&format!(" · {}", t("drift.task.byYou")));
        }
        if task.held && !task.delivered {
            said.push_str(&format!(" · {}", t("drift.task.held")));
        }
        let owed = task.delivery_error.as_ref().filter(|_| !task.delivered).map(|reason| {
            div()
                .flex_shrink_0()
                .text_color(color::warn())
                .child(format!(" · {}", t_with("drift.task.owed", &[("reason", reason)])))
        });
        let text = div()
            .flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(color::ink())
                    .child(task.description.clone()),
            )
            .child(div().flex_shrink_0().text_color(color::ink_faint()).child(said))
            .children(owed)
            .children(activity.map(|activity| {
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(type_::code_font())
                    .text_color(color::accent().opacity(0.8))
                    .child(format!(" · {activity}"))
            }));
        let live = active(task.state);
        let front = (live && self.running.contains(&task.parent_session_id)).then(|| {
            let (session, id, what) = (
                task.parent_session_id.clone(),
                task.id.clone(),
                task.description.clone(),
            );
            row_button(
                format!("task-front-{}", task.id),
                t("drift.front.front"),
                t("drift.front.frontHint"),
                false,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                let front = FrontBody {
                    task_id: Some(id.clone()),
                    process_id: None,
                };
                shell.bring_to_front(session.clone(), front, what.clone(), cx)
            }))
        });
        let stop = live.then(|| {
            let id = task.id.clone();
            row_button(
                format!("task-stop-{}", task.id),
                t("drift.task.stop"),
                t("drift.task.stopHint"),
                true,
            )
            .on_click(cx.listener(move |shell, _, _, cx| shell.stop_task(id.clone(), cx)))
        });
        let worker = task.session_id.clone();
        let open = control::hinted(
            div()
                .id(SharedString::from(format!("task-open-{}", task.id)))
                .flex()
                .items_center()
                .justify_center()
                .size(px(20.))
                .flex_shrink_0()
                .rounded(corner_px(4.))
                .cursor_pointer()
                .hover(|button| button.bg(color::overlay()))
                .child(
                    svg()
                        .path("icons/arrow-up-right.svg")
                        .size(icon_px(14.))
                        .text_color(color::ink_faint()),
                )
                .on_click(cx.listener(move |shell, _, window, cx| shell.open(Some(worker.clone()), window, cx))),
            t("drift.thread.openSubagent"),
        );
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(corner_px(6.))
            .px(px(8.))
            .py(px(4.))
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .child(task_dot(task))
            .child(text)
            .children(front)
            .children(stop)
            .child(open)
            .into_any_element()
    }

    fn process_row(&self, process: &ProcessRecord, cx: &mut Context<Self>) -> AnyElement {
        let id = process.id.clone();
        let running = process.state == ProcessState::Running;
        let output = self.docks.outputs.get(&id);
        let span = process_span(process.ended_at.unwrap_or_else(crate::clock::now_ms) - process.started_at);
        let newest = process.last_line.clone().filter(|_| output.is_none()).map(|line| {
            div()
                .min_w_0()
                .truncate()
                .font_family(type_::code_font())
                .text_color(color::accent().opacity(0.8))
                .child(format!(" · {line}"))
        });
        let toggled = id.clone();
        let title = control::hinted(
            div()
                .id(SharedString::from(format!("process-row-{id}")))
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .overflow_hidden()
                .whitespace_nowrap()
                .cursor_pointer()
                .on_click(cx.listener(move |shell, _, _, cx| shell.toggle_output(toggled.clone(), cx)))
                .child(chevron(output.is_some()))
                .child(dot(
                    format!("process-dot-{id}"),
                    Some(process_tone(process)),
                    None,
                    running,
                ))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(color::ink())
                                .child(process.description.clone()),
                        )
                        .child(div().flex_shrink_0().text_color(color::ink_faint()).child(format!(
                            " · {} · {} · {span}",
                            t("drift.process.label"),
                            process_state(process)
                        )))
                        .children(newest),
                ),
            process.command.clone(),
        );
        let link = process.url.clone().map(|url| {
            let link = div()
                .id(SharedString::from(format!("process-link-{id}")))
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
        let front = (running && self.running.contains(&process.session_id)).then(|| {
            let (session, process_id, what) = (process.session_id.clone(), id.clone(), process.description.clone());
            row_button(
                format!("process-front-{id}"),
                t("drift.front.front"),
                t("drift.front.frontHint"),
                false,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                let front = FrontBody {
                    process_id: Some(process_id.clone()),
                    task_id: None,
                };
                shell.bring_to_front(session.clone(), front, what.clone(), cx)
            }))
        });
        let stop = running.then(|| {
            let stopping = id.clone();
            row_button(
                format!("process-halt-{id}"),
                t("drift.task.stop"),
                t("drift.process.stopHint"),
                true,
            )
            .on_click(cx.listener(move |shell, _, _, cx| shell.stop_process(stopping.clone(), cx)))
        });
        let line = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(4.))
            .child(title)
            .children(link)
            .children(front)
            .children(stop);
        div()
            .rounded(corner_px(6.))
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .child(line)
            .children(output.map(|output| self.output_pane(process, output, cx)))
            .into_any_element()
    }

    /// What an opened process row printed, newest at the end, with a way to its whole log.
    fn output_pane(&self, process: &ProcessRecord, output: &str, cx: &mut Context<Self>) -> AnyElement {
        let cleaned = crate::transcript::clean(output);
        let printed = cleaned.trim_end().trim_start_matches('\n').to_string();
        let log = process.log.clone();
        let full = (!log.is_empty()).then(|| {
            div()
                .id(SharedString::from(format!("process-log-{}", process.id)))
                .cursor_pointer()
                .text_color(color::accent().opacity(0.8))
                .hover(|link| link.underline())
                .child(t("drift.shell.openFull"))
                .on_click(cx.listener(move |shell, _, _, cx| shell.open_file(&log, None, cx)))
        });
        div()
            .pl(px(24.))
            .pr(px(8.))
            .pb(px(6.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .id(SharedString::from(format!("process-output-{}", process.id)))
                    .max_h(px(OUTPUT_HEIGHT))
                    .overflow_y_scroll()
                    .rounded(corner_px(6.))
                    .border_1()
                    .border_color(color::edge())
                    .px(px(10.))
                    .py(px(6.))
                    .font_family(type_::code_font())
                    .line_height(text_px(18.))
                    .child(
                        div()
                            .text_color(color::ink_faint())
                            .child(format!("$ {}", process.command)),
                    )
                    .when(!printed.is_empty(), |pane| pane.child(printed)),
            )
            .children(full)
            .into_any_element()
    }

    fn toggle_output(&mut self, id: String, cx: &mut Context<Self>) {
        if self.docks.outputs.remove(&id).is_none() {
            self.docks.outputs.insert(id.clone(), String::new());
            self.read_output(id, cx);
        }
        self.poll_outputs(cx);
        cx.notify();
    }

    fn read_output(&mut self, id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let Ok(output) = client.process_output(&id).await else {
                return;
            };
            this.update(cx, |this, cx| {
                if let Some(shown) = this.docks.outputs.get_mut(&id) {
                    *shown = output;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Open rows of running processes read their output each second; the loop ends once there are none.
    fn poll_outputs(&mut self, cx: &mut Context<Self>) {
        let session = self.docks.session.clone().unwrap_or_default();
        let wanted = self.watched_outputs(&session);
        if wanted.is_empty() {
            self.docks.poll = None;
            return;
        }
        if self.docks.poll.is_some() {
            return;
        }
        self.docks.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(OUTPUT_POLL).await;
                let more = this.update(cx, |this, cx| {
                    let watched = this.watched_outputs(&session);
                    for id in &watched {
                        this.read_output(id.clone(), cx);
                    }
                    if watched.is_empty() {
                        this.docks.poll = None;
                    }
                    !watched.is_empty()
                });
                if !more.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    fn watched_outputs(&self, session: &str) -> Vec<String> {
        self.work
            .processes(session)
            .iter()
            .filter(|process| process.state == ProcessState::Running && self.docks.outputs.contains_key(&process.id))
            .map(|process| process.id.clone())
            .collect()
    }

    pub fn stop_task(&mut self, id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.abort_task(&id).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    /// Has the running turn wait for this background command or subagent before its next step.
    pub fn bring_to_front(&mut self, session: String, front: FrontBody, what: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let brought = client.to_front(&session, front).await;
            this.update(cx, |this, cx| match brought {
                Ok(()) => this.inform(format!("{}: {what}", t("drift.front.brought")), cx),
                Err(error) => {
                    let said = format!("{}: {error}", t("drift.front.frontFailed"));
                    this.fail_with(said, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The call the turn waits for goes on in the background.
    pub fn move_to_background(&mut self, session: String, call: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.to_background(&session, &call).await {
                let said = format!("{}: {error}", t("drift.front.backgroundFailed"));
                this.update(cx, |this, cx| this.fail_with(said, cx)).ok();
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use drift_engine::session::tasks::TaskRecord;

    use super::dock_tasks;

    fn task(id: &str, state: &str, delivered: bool, created_at: i64) -> TaskRecord {
        serde_json::from_value(serde_json::json!({
            "id": id, "parentSessionId": "p", "sessionId": id, "callId": id, "description": id,
            "agent": "general", "mode": "background", "reason": "requested", "state": state,
            "delivered": delivered, "held": false, "createdAt": created_at,
        }))
        .expect("a task")
    }

    #[test]
    fn the_dock_puts_running_work_first_and_history_newest_first() {
        let tasks = [
            task("old", "replied", true, 1),
            task("queued", "queued", false, 2),
            task("owed", "replied", false, 3),
            task("running", "running", false, 4),
            task("new", "replied", true, 5),
        ];
        let order: Vec<_> = dock_tasks(&tasks).into_iter().map(|task| task.id).collect();
        assert_eq!(order, ["running", "queued", "owed", "new", "old"]);
    }

    #[test]
    fn a_dock_with_only_delivered_history_is_empty() {
        assert!(dock_tasks(&[task("done", "replied", true, 1)]).is_empty());
    }
}

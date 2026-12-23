//! What runs beside each conversation: the workers (subagents) it launched and the commands it started, as the
//! engine last said, and the subagents' own conversations, listed under their parent in the sidebar.

use std::collections::HashMap;

use drift_engine::background::{ProcessRecord, ProcessState};
use drift_engine::event::{Event, SessionStatus};
use drift_engine::session::tasks::{Mode, TaskRecord, TaskState};
use drift_engine::session::types::{Part, PartRow, Session, Todo, ToolStatus, Visibility};
use gpui_kit::Context;

use crate::app::Shell;
use crate::tools::Call;

#[derive(Default)]
pub struct Work {
    /// Each conversation's workers, by the conversation that launched them.
    tasks: HashMap<String, Vec<TaskRecord>>,
    /// Each conversation's background commands.
    processes: HashMap<String, Vec<ProcessRecord>>,
    /// Each conversation's todo list.
    todos: HashMap<String, Vec<Todo>>,
    /// Subagents' conversations, by their parent's id, newest first.
    children: HashMap<String, Vec<Session>>,
    /// Each running turn's open tool calls by part id, and whether each only waits on background work.
    calls: HashMap<String, HashMap<String, bool>>,
    /// How far each conversation has got, as its calls arrive: what a subagent's row says while it works.
    activity: HashMap<String, Activity>,
}

/// The calls a conversation has made since the window started following it, and the one at work now.
#[derive(Clone, Default, PartialEq)]
pub struct Activity {
    pub tools: usize,
    last: String,
    pub current: Option<String>,
}

/// The background work a conversation has going: workers launched in the background, and commands.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Background {
    pub workers: usize,
    pub commands: usize,
}

fn active(state: TaskState) -> bool {
    matches!(state, TaskState::Queued | TaskState::Running | TaskState::Waiting)
}

/// A call that only waits on background work: a `process` wait, or a `task_output` that waits.
fn waits_on_background(name: &str, input: &serde_json::Value) -> bool {
    match name {
        "process" => input["action"] == "wait",
        "task_output" => input["wait_seconds"].as_f64().is_some_and(|seconds| seconds > 0.),
        _ => false,
    }
}

fn upsert<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T) -> bool) {
    match list.iter_mut().find(|known| same(known)) {
        Some(known) => *known = item,
        None => list.push(item),
    }
}

impl Work {
    /// Takes a task or process event; `false` for any other.
    pub fn apply(&mut self, event: &Event) -> bool {
        match event {
            Event::TaskUpdated { task } => {
                let tasks = self.tasks.entry(task.parent_session_id.clone()).or_default();
                upsert(tasks, task.clone(), |known| known.id == task.id);
            }
            Event::ProcessUpdated { process } => {
                let processes = self.processes.entry(process.session_id.clone()).or_default();
                upsert(processes, process.clone(), |known| known.id == process.id);
            }
            Event::TodoUpdated { session_id, todos } => {
                self.todos.insert(session_id.clone(), todos.clone());
            }
            _ => return false,
        }
        true
    }

    /// Follows the tool calls open in each turn; the event still goes on to whoever else takes it.
    pub fn note(&mut self, event: &Event) {
        match event {
            Event::PartCreated { part } | Event::PartUpdated { part } => self.note_part(part),
            Event::SessionStatusChanged { session_id, status } if *status != SessionStatus::Running => {
                self.calls.remove(session_id);
            }
            _ => {}
        }
    }

    pub fn note_part(&mut self, row: &PartRow) {
        let Part::ToolCall {
            name, input, status, ..
        } = &row.part
        else {
            return;
        };
        let activity = self.activity.entry(row.session_id.clone()).or_default();
        if activity.last != row.id {
            activity.tools += 1;
            activity.last = row.id.clone();
        }
        let working = matches!(status, ToolStatus::Pending | ToolStatus::Running);
        activity.current = working
            .then(|| Call::of(&row.part).map(|call| call.label().title))
            .flatten();
        let calls = self.calls.entry(row.session_id.clone()).or_default();
        match status {
            ToolStatus::Pending | ToolStatus::Running => {
                calls.insert(row.id.clone(), waits_on_background(name, input));
            }
            _ => {
                calls.remove(&row.id);
            }
        }
    }

    /// The workers `session_id` launched, and how far each has got.
    pub fn delegation(&self, session_id: &str) -> (Vec<TaskRecord>, HashMap<String, Activity>) {
        let tasks = self.tasks.get(session_id).cloned().unwrap_or_default();
        let activity = tasks
            .iter()
            .filter_map(|task| Some((task.session_id.clone(), self.activity.get(&task.session_id)?.clone())))
            .collect();
        (tasks, activity)
    }

    pub fn tasks(&self, session_id: &str) -> &[TaskRecord] {
        self.tasks.get(session_id).map_or(&[], Vec::as_slice)
    }

    pub fn processes(&self, session_id: &str) -> &[ProcessRecord] {
        self.processes.get(session_id).map_or(&[], Vec::as_slice)
    }

    pub fn todos(&self, session_id: &str) -> &[Todo] {
        self.todos.get(session_id).map_or(&[], Vec::as_slice)
    }

    /// The call a conversation is at work on now.
    pub fn activity(&self, session_id: &str) -> Option<String> {
        self.activity.get(session_id)?.current.clone()
    }

    /// The turn has calls open and every one of them only waits on background work.
    pub fn only_waits(&self, session_id: &str) -> bool {
        self.calls
            .get(session_id)
            .is_some_and(|calls| !calls.is_empty() && calls.values().all(|waits| *waits))
    }

    /// Keeps a subagent's conversation under its parent; `false` for one listed in its own right.
    pub fn put_child(&mut self, session: &Session) -> bool {
        for children in self.children.values_mut() {
            children.retain(|known| known.id != session.id);
        }
        let Some(parent) = session
            .parent_id
            .as_ref()
            .filter(|_| session.visibility == Visibility::Hidden)
        else {
            return false;
        };
        if session.archived_at.is_none() {
            let children = self.children.entry(parent.clone()).or_default();
            children.push(session.clone());
            children.sort_by_key(|child| std::cmp::Reverse(child.created_at));
        }
        true
    }

    pub fn drop_session(&mut self, session_id: &str) {
        for children in self.children.values_mut() {
            children.retain(|known| known.id != session_id);
        }
    }

    pub fn children(&self, parent: &str) -> &[Session] {
        self.children.get(parent).map_or(&[], Vec::as_slice)
    }

    pub fn child(&self, session_id: &str) -> Option<&Session> {
        self.children.values().flatten().find(|child| child.id == session_id)
    }

    /// The newest worker whose transcript `session_id` is.
    pub fn worker(&self, session_id: &str) -> Option<&TaskRecord> {
        self.tasks
            .values()
            .flatten()
            .filter(|task| task.session_id == session_id)
            .max_by_key(|task| task.created_at)
    }

    pub fn queued(&self, session_id: &str) -> bool {
        self.worker(session_id)
            .is_some_and(|task| task.state == TaskState::Queued)
    }

    pub fn background_worker(&self, session_id: &str) -> bool {
        self.worker(session_id)
            .is_some_and(|task| task.mode == Mode::Background)
    }

    pub fn working(&self, session_id: &str) -> bool {
        self.worker(session_id).is_some_and(|task| active(task.state))
    }

    pub fn background(&self, session_id: &str) -> Background {
        let workers = self.tasks.get(session_id).map_or(0, |tasks| {
            tasks
                .iter()
                .filter(|task| task.mode == Mode::Background && active(task.state))
                .count()
        });
        let commands = self.processes.get(session_id).map_or(0, |processes| {
            processes
                .iter()
                .filter(|process| process.state == ProcessState::Running)
                .count()
        });
        Background { workers, commands }
    }
}

impl Shell {
    /// `--stage workers`: under the open conversation, a worker at work with one of its own queued in the background,
    /// and a background command the conversation waits on.
    #[cfg(feature = "snapshot")]
    pub fn stage_workers(&mut self, cx: &mut Context<Self>) {
        let Some(parent) = self.open_session(cx).and_then(|id| self.session(&id).cloned()) else {
            return;
        };
        let child = |id: &str, over: &str, title: &str| Session {
            id: id.into(),
            parent_id: Some(over.into()),
            visibility: Visibility::Hidden,
            title: title.into(),
            ..parent.clone()
        };
        let task = |id: &str, parent: &str, worker: &str, mode: &str, state: &str| {
            serde_json::from_value::<TaskRecord>(serde_json::json!({
                "id": id, "parentSessionId": parent, "sessionId": worker, "callId": id, "description": "staged",
                "agent": "general", "mode": mode, "reason": "requested", "state": state, "delivered": false,
                "held": false, "createdAt": 0,
            }))
            .expect("a staged task")
        };
        let first = child("staged-a", &parent.id, "Map the sidebar's row states");
        let nested = child("staged-b", "staged-a", "Read the web sidebar");
        self.work.put_child(&first);
        self.work.put_child(&nested);
        self.work.tasks.insert(
            parent.id.clone(),
            vec![task("t1", &parent.id, "staged-a", "foreground", "running")],
        );
        self.work.tasks.insert(
            "staged-a".into(),
            vec![task("t2", "staged-a", "staged-b", "background", "queued")],
        );
        self.running.insert("staged-a".into());
        let process = serde_json::json!([{ "id": "p1", "sessionId": parent.id, "command": "bun run dev",
            "description": "dev server", "state": "running", "startedAt": 0, "log": "" }]);
        self.work.processes.insert(
            parent.id.clone(),
            serde_json::from_value(process).expect("a staged process"),
        );
        cx.notify();
    }

    /// Reads the calls open in a running turn's newest message, which live events only report as they change.
    pub fn read_calls(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let Ok(newest) = client.messages(&session_id, None, 1).await else {
                return;
            };
            this.update(cx, |this, cx| {
                for row in newest.iter().flat_map(|message| &message.parts) {
                    this.work.note_part(row);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Tells the transcript about the open conversation's workers, for their rows.
    pub fn share_work(&self, cx: &mut Context<Self>) {
        let Some(open) = self.open_session(cx) else {
            return;
        };
        let (tasks, activity) = self.work.delegation(&open);
        let processes = self.work.processes.get(&open).cloned().unwrap_or_default();
        let waits = self
            .work
            .only_waits(&open)
            .then(|| crate::sidebar::waiting_text(self.work.background(&open)));
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_waits(waits, cx);
            transcript.set_work(tasks, activity, processes, cx);
        });
    }

    /// Reads a conversation's workers, commands and subagents' conversations, as opening it or a restart needs.
    pub fn read_work(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let tasks = client.tasks(&session_id).await;
            let processes = client.processes(&session_id).await;
            let children = client.children(&session_id).await;
            let todos = client.todos(&session_id).await;
            this.update(cx, |this, cx| {
                if let Ok(tasks) = tasks {
                    this.work.tasks.insert(session_id.clone(), tasks);
                }
                if let Ok(processes) = processes {
                    this.work.processes.insert(session_id.clone(), processes);
                }
                if let Ok(todos) = todos {
                    this.work.todos.insert(session_id.clone(), todos);
                }
                this.share_work(cx);
                for child in children.iter().flatten() {
                    this.work.put_child(child);
                    if child.running && this.running.insert(child.id.clone()) {
                        this.read_calls(child.id.clone(), cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use drift_engine::event::{Event, SessionStatus};
    use drift_engine::session::types::PartRow;

    use super::Work;

    fn call(id: &str, name: &str, input: serde_json::Value, status: &str) -> Event {
        let part: PartRow = serde_json::from_value(serde_json::json!({
            "id": id, "messageId": "m", "sessionId": "s", "type": "tool_call", "callId": id, "name": name,
            "input": input, "status": status,
        }))
        .expect("a tool call part");
        Event::PartUpdated { part }
    }

    #[test]
    fn a_turn_only_waits_while_every_open_call_waits_on_background_work() {
        let mut work = Work::default();
        assert!(!work.only_waits("s"), "no calls open");
        work.note(&call(
            "a",
            "process",
            serde_json::json!({ "action": "wait" }),
            "running",
        ));
        assert!(work.only_waits("s"));
        work.note(&call("b", "bash", serde_json::json!({ "command": "ls" }), "running"));
        assert!(!work.only_waits("s"), "a call that works");
        work.note(&call("b", "bash", serde_json::json!({ "command": "ls" }), "done"));
        work.note(&call(
            "c",
            "task_output",
            serde_json::json!({ "wait_seconds": 30 }),
            "pending",
        ));
        assert!(work.only_waits("s"));
        work.note(&Event::SessionStatusChanged {
            session_id: "s".into(),
            status: SessionStatus::Idle,
        });
        assert!(!work.only_waits("s"), "the turn ended");
    }
}

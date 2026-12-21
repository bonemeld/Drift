//! What runs beside each conversation: the workers (subagents) it launched and the commands it started, as the
//! engine last said, and the subagents' own conversations, listed under their parent in the sidebar.

use std::collections::HashMap;

use drift_engine::background::{ProcessRecord, ProcessState};
use drift_engine::event::Event;
use drift_engine::session::tasks::{Mode, TaskRecord, TaskState};
use drift_engine::session::types::{Session, Visibility};
use gpui_kit::Context;

use crate::app::Shell;

#[derive(Default)]
pub struct Work {
    /// Each conversation's workers, by the conversation that launched them.
    tasks: HashMap<String, Vec<TaskRecord>>,
    /// Each conversation's background commands.
    processes: HashMap<String, Vec<ProcessRecord>>,
    /// Subagents' conversations, by their parent's id, newest first.
    children: HashMap<String, Vec<Session>>,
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
            _ => return false,
        }
        true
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

    /// Reads a conversation's workers, commands and subagents' conversations, as opening it or a restart needs.
    pub fn read_work(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let tasks = client.tasks(&session_id).await;
            let processes = client.processes(&session_id).await;
            let children = client.children(&session_id).await;
            this.update(cx, |this, cx| {
                if let Ok(tasks) = tasks {
                    this.work.tasks.insert(session_id.clone(), tasks);
                }
                if let Ok(processes) = processes {
                    this.work.processes.insert(session_id.clone(), processes);
                }
                for child in children.iter().flatten() {
                    this.work.put_child(child);
                    if child.running {
                        this.running.insert(child.id.clone());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

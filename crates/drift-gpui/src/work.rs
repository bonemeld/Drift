//! What runs beside each conversation: the workers (subagents) it launched and the commands it started, as the
//! engine last said, and the subagents' own conversations, listed under their parent in the sidebar.

use std::collections::HashMap;
use std::time::Duration;

use drift_types::event::{Event, SessionStatus};
use drift_types::process::{ProcessRecord, ProcessState};
use drift_types::session::{Part, PartRow, Session, Todo, ToolStatus, Visibility};
use drift_types::task::{Mode, TaskRecord, TaskState};
use futures_util::join;
use gpui_kit::Context;

use crate::app::Shell;
use crate::engine::Error;
use crate::tools::Call;

/// How often a read of a conversation's work that failed is tried again, and how long after the first failure.
const TRIES: u32 = 5;
const TRY_AGAIN: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Work {
    /// Each conversation's workers, by the conversation that launched them.
    tasks: HashMap<String, Vec<TaskRecord>>,
    /// The newest task for each child session, by parent and slot in its task list.
    latest: HashMap<String, (String, usize)>,
    /// Each conversation's background commands.
    processes: HashMap<String, Vec<ProcessRecord>>,
    /// Each conversation's todo list.
    todos: HashMap<String, Vec<Todo>>,
    /// Subagents' conversations, by their parent's id, oldest first.
    children: HashMap<String, Vec<Session>>,
    /// Each running turn's open tool calls by part id, and whether each only waits on background work.
    calls: HashMap<String, HashMap<String, bool>>,
    /// How far each conversation has got, as its calls arrive: what a subagent's row says while it works.
    activity: HashMap<String, Activity>,
    news: News,
}

/// What events said while a read was under way: its answer may be older, and must not take that back.
#[derive(Default)]
struct News {
    clock: u64,
    heard: HashMap<About, u64>,
    /// The conversations being read, and when each was last asked for.
    asked: HashMap<String, u64>,
}

/// What an event told of, by id.
#[derive(PartialEq, Eq, Hash)]
enum About {
    Task(String),
    Process(String),
    Todos(String),
    Session(String),
    Running(String),
}

impl News {
    fn hear(&mut self, event: &Event) {
        if self.asked.is_empty() {
            return;
        }
        let about = match event {
            Event::TaskUpdated { task } => About::Task(task.id.clone()),
            Event::ProcessUpdated { process } => About::Process(process.id.clone()),
            Event::TodoUpdated { session_id, .. } => About::Todos(session_id.clone()),
            Event::SessionCreated { session } | Event::SessionUpdated { session } => About::Session(session.id.clone()),
            Event::SessionDeleted { session_id } => About::Session(session_id.clone()),
            Event::SessionStatusChanged { session_id, .. } => About::Running(session_id.clone()),
            _ => return,
        };
        self.clock += 1;
        self.heard.insert(about, self.clock);
    }

    fn ask(&mut self, session_id: &str) -> u64 {
        self.clock += 1;
        self.asked.insert(session_id.into(), self.clock);
        self.clock
    }

    /// Whether this answer is still wanted: a later read of the same conversation takes its place.
    fn wants(&self, session_id: &str, asked: u64) -> bool {
        self.asked.get(session_id) == Some(&asked)
    }

    fn since(&self, asked: u64, about: &About) -> bool {
        self.heard.get(about).is_some_and(|heard| *heard > asked)
    }

    fn answered(&mut self, session_id: &str) {
        self.asked.remove(session_id);
        if self.asked.is_empty() {
            self.heard.clear();
        }
    }

    /// `read`, but with what events said since it was asked for as `known` has it.
    fn merge<T: Clone>(&self, asked: u64, read: Vec<T>, known: &[T], about: impl Fn(&T) -> About) -> Vec<T> {
        let newer = |item: &&T| self.since(asked, &about(item));
        let mut merged: Vec<T> = read.into_iter().filter(|item| !newer(&item)).collect();
        merged.extend(known.iter().filter(newer).cloned());
        merged
    }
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

pub(crate) fn upsert<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T) -> bool) -> usize {
    if let Some(index) = list.iter().rposition(same) {
        list[index] = item;
        index
    } else {
        list.push(item);
        list.len() - 1
    }
}

impl Work {
    /// Takes a task or process event; `false` for any other.
    pub fn apply(&mut self, event: &Event) -> bool {
        match event {
            Event::TaskUpdated { task } => {
                let tasks = self.tasks.entry(task.parent_session_id.clone()).or_default();
                let index = upsert(tasks, task.clone(), |known| known.id == task.id);
                self.index_worker(&task.parent_session_id, index);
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
        self.news.hear(event);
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

    /// The conversations to read again after events were missed: whatever had work going may have none left, and an
    /// answer still on its way is from before. The calls open then are forgotten.
    pub fn missed_events(&mut self) -> Vec<String> {
        self.calls.clear();
        let workers = self
            .tasks
            .iter()
            .filter(|(_, tasks)| tasks.iter().any(|task| active(task.state)));
        let running = |process: &ProcessRecord| process.state == ProcessState::Running;
        let commands = self
            .processes
            .iter()
            .filter(|(_, processes)| processes.iter().any(running));
        workers
            .map(|(id, _)| id)
            .chain(commands.map(|(id, _)| id))
            .chain(self.news.asked.keys())
            .cloned()
            .collect()
    }

    fn put_tasks(&mut self, session_id: &str, asked: u64, read: Vec<TaskRecord>) {
        let known = self.tasks(session_id);
        let tasks = self.news.merge(asked, read, known, |task| About::Task(task.id.clone()));
        let count = tasks.len();
        self.tasks.insert(session_id.into(), tasks);
        self.latest.retain(|_, (parent, _)| parent != session_id);
        for index in 0..count {
            self.index_worker(session_id, index);
        }
    }

    fn put_processes(&mut self, session_id: &str, asked: u64, read: Vec<ProcessRecord>) {
        let about = |process: &ProcessRecord| About::Process(process.id.clone());
        let processes = self.news.merge(asked, read, self.processes(session_id), about);
        self.processes.insert(session_id.into(), processes);
    }

    fn put_todos(&mut self, session_id: &str, asked: u64, read: Vec<Todo>) {
        if !self.news.since(asked, &About::Todos(session_id.into())) {
            self.todos.insert(session_id.into(), read);
        }
    }

    /// The workers `session_id` launched, and how far each has got.
    pub fn delegation(&self, session_id: &str) -> (Vec<TaskRecord>, HashMap<String, Activity>) {
        let tasks = self.tasks.get(session_id).cloned().unwrap_or_default();
        let activity = tasks
            .iter()
            .filter(|task| active(task.state))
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
            children.sort_by_key(|child| child.created_at);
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

    fn index_worker(&mut self, parent: &str, index: usize) {
        let task = &self.tasks[parent][index];
        if self
            .worker(&task.session_id)
            .is_none_or(|old| (old.created_at, &old.id) < (task.created_at, &task.id))
        {
            self.latest.insert(task.session_id.clone(), (parent.into(), index));
        }
    }

    fn worker(&self, session_id: &str) -> Option<&TaskRecord> {
        let (parent, index) = self.latest.get(session_id)?;
        self.tasks.get(parent)?.get(*index)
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

/// A conversation's workers, commands, subagents' conversations and todos, as far as each could be read.
type Read = (
    Result<Vec<TaskRecord>, Error>,
    Result<Vec<ProcessRecord>, Error>,
    Result<Vec<Session>, Error>,
    Result<Vec<Todo>, Error>,
);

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
        self.work.put_tasks(
            &parent.id,
            0,
            vec![task("t1", &parent.id, "staged-a", "foreground", "running")],
        );
        self.work.put_tasks(
            "staged-a",
            0,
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

    pub fn share_progress(&self, part: &PartRow, cx: &mut Context<Self>) {
        let Some(open) = self.open_session(cx) else {
            return;
        };
        if open == part.session_id {
            self.share_waits(&open, cx);
        } else if self
            .work
            .worker(&part.session_id)
            .is_some_and(|task| task.parent_session_id == open)
            && let Some(activity) = self.work.activity.get(&part.session_id)
        {
            self.transcript.update(cx, |transcript, cx| {
                transcript.set_activity(&part.session_id, activity, cx);
            });
        }
    }

    fn share_waits(&self, open: &str, cx: &mut Context<Self>) {
        let waits = self
            .work
            .only_waits(open)
            .then(|| crate::sidebar::waiting_text(self.work.background(open)));
        self.transcript
            .update(cx, |transcript, cx| transcript.set_waits(waits, cx));
    }

    pub fn share_change(&self, event: &Event, cx: &mut Context<Self>) {
        let session = match event {
            Event::TaskUpdated { task } => &task.parent_session_id,
            Event::ProcessUpdated { process } => &process.session_id,
            _ => return,
        };
        if self.transcript.read(cx).session_id() == Some(session) {
            self.share_waits(session, cx);
            self.transcript
                .update(cx, |transcript, cx| transcript.update_work(event, cx));
        }
    }

    fn share_work(&self, open: &str, cx: &mut Context<Self>) {
        if self.transcript.read(cx).session_id() != Some(open) {
            return;
        }
        self.share_waits(open, cx);
        let (tasks, activity) = self.work.delegation(open);
        let processes = self.work.processes.get(open).cloned().unwrap_or_default();
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_work(tasks, activity, processes, cx);
        });
    }

    /// Reads a conversation's workers, commands and subagents' conversations, as opening it or a restart needs.
    pub fn read_work(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let asked = self.work.news.ask(&session_id);
        cx.spawn(async move |this, cx| {
            for tried in 0..TRIES {
                let read = join!(
                    client.tasks(&session_id),
                    client.processes(&session_id),
                    client.children(&session_id),
                    client.todos(&session_id),
                );
                let whole = read.0.is_ok() && read.1.is_ok() && read.2.is_ok() && read.3.is_ok();
                let last = whole || tried + 1 == TRIES;
                let done = this.update(cx, |this, cx| {
                    if !this.work.news.wants(&session_id, asked) {
                        return true;
                    }
                    this.put_work(&session_id, asked, read, cx);
                    if last {
                        this.work.news.answered(&session_id);
                    }
                    last
                });
                if done.unwrap_or(true) {
                    return;
                }
                cx.background_executor().timer(TRY_AGAIN * 2_u32.pow(tried)).await;
            }
        })
        .detach();
    }

    fn put_work(&mut self, session_id: &str, asked: u64, read: Read, cx: &mut Context<Self>) {
        let (tasks, processes, children, todos) = read;
        if let Ok(tasks) = tasks {
            self.work.put_tasks(session_id, asked, tasks);
        }
        if let Ok(processes) = processes {
            self.work.put_processes(session_id, asked, processes);
        }
        if let Ok(todos) = todos {
            self.work.put_todos(session_id, asked, todos);
        }
        self.share_work(session_id, cx);
        for child in children.iter().flatten() {
            if !self.work.news.since(asked, &About::Session(child.id.clone())) {
                self.work.put_child(child);
            }
            let newer = self.work.news.since(asked, &About::Running(child.id.clone()));
            if child.running && !newer && self.running.insert(child.id.clone()) {
                self.read_calls(child.id.clone(), cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use drift_types::event::{Event, SessionStatus};
    use drift_types::session::PartRow;

    use drift_types::task::TaskRecord;

    use super::Work;

    fn task(id: &str, state: &str) -> TaskRecord {
        serde_json::from_value(serde_json::json!({
            "id": id, "parentSessionId": "p", "sessionId": format!("{id}-own"), "callId": id, "description": "",
            "agent": "general", "mode": "background", "reason": "requested", "state": state, "delivered": false,
            "held": false, "createdAt": 0,
        }))
        .expect("a task")
    }

    fn hear(work: &mut Work, task: TaskRecord) {
        let event = Event::TaskUpdated { task };
        work.note(&event);
        work.apply(&event);
    }

    #[test]
    fn a_resumed_worker_keeps_its_newest_state_through_late_updates_and_reloads() {
        let mut work = Work::default();
        let old = task("first", "replied");
        let mut resumed = task("second", "running");
        resumed.session_id.clone_from(&old.session_id);
        resumed.created_at = old.created_at + 1;
        hear(&mut work, resumed.clone());
        hear(&mut work, old.clone());
        assert!(work.working(&old.session_id));
        work.put_tasks("p", 0, vec![old.clone(), resumed]);
        assert!(work.working(&old.session_id));
        work.put_tasks("p", 0, vec![old.clone()]);
        assert!(!work.working(&old.session_id));
        work.put_tasks("p", 0, Vec::new());
        assert!(work.worker(&old.session_id).is_none());
    }

    #[test]
    fn an_older_answer_never_brings_a_finished_worker_back() {
        let mut work = Work::default();
        hear(&mut work, task("a", "running"));
        let asked = work.news.ask("p");
        hear(&mut work, task("a", "replied"));
        hear(&mut work, task("b", "running"));
        work.put_tasks("p", asked, vec![task("a", "running"), task("c", "running")]);
        work.news.answered("p");
        assert!(!work.working("a-own"), "it finished while the answer was on its way");
        assert!(work.working("b-own"), "it started then");
        assert!(work.working("c-own"));

        let asked = work.news.ask("p");
        work.put_tasks("p", asked, vec![task("b", "replied"), task("c", "running")]);
        assert!(!work.working("b-own"), "nothing newer was heard");
    }

    #[test]
    fn missed_events_have_all_that_was_at_work_read_again() {
        let mut work = Work::default();
        hear(&mut work, task("a", "running"));
        assert_eq!(work.missed_events(), ["p"]);
        hear(&mut work, task("a", "replied"));
        assert!(work.missed_events().is_empty());

        let before = work.news.ask("p");
        assert_eq!(work.missed_events(), ["p"], "its answer is from before");
        work.news.ask("p");
        assert!(!work.news.wants("p", before));
    }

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

//! A subagent as it is recorded: who launched it, how it runs, and how it ended.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Foreground,
    Background,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Foreground => "foreground",
            Self::Background => "background",
        }
    }

    pub fn parse(text: &str) -> Self {
        if text == "background" {
            Self::Background
        } else {
            Self::Foreground
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// Launched in the background and waiting for a free slot.
    Queued,
    Running,
    /// Waiting on a command it started with `wake`; it holds no slot until the command ends and it runs again.
    Waiting,
    Replied,
    Failed,
    Stopped,
    /// The engine stopped while it ran; it is never rerun by itself.
    Interrupted,
}

impl TaskState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Replied => "replied",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "queued" => Self::Queued,
            "running" => Self::Running,
            "waiting" => Self::Waiting,
            "replied" => Self::Replied,
            "stopped" => Self::Stopped,
            "interrupted" => Self::Interrupted,
            _ => Self::Failed,
        }
    }

    pub fn is_terminal(self) -> bool {
        !matches!(self, Self::Queued | Self::Running | Self::Waiting)
    }
}

/// One worker: who launched it, how it runs and why, how it ended, and whether its parent has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskRecord {
    pub id: String,
    pub parent_session_id: String,
    /// The worker's own transcript.
    pub session_id: String,
    /// The `task` call that launched it.
    pub call_id: String,
    pub description: String,
    pub agent: String,
    pub mode: Mode,
    /// Why this mode: `requested`, `agent default`, `default`, `background turned off`, or `user` when the user started it.
    pub reason: String,
    pub state: TaskState,
    /// Left out of a session's task list, which no screen reads it from; `GET /tasks/{id}` and `task.updated` carry it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// Once it has ended, the files its transcript changed, so a turn lists them without loading that transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<Vec<WorkerEdit>>,
    /// The result reached the parent (as the call's own result, or delivered later).
    pub delivered: bool,
    /// Kept from waking a stopped parent; it goes along with the parent's next prompt instead.
    pub held: bool,
    /// Why this owed result has not been handed over yet; it is retried when that may have changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_error: Option<String>,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// The owner's Stop count when it was launched.
    #[serde(skip)]
    pub generation: i64,
    /// What it uses that Settings may cap, such as `gpu`; it waits while a tag's subagents are at its limit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// One file a worker changed, with the lines its calls added and removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WorkerEdit {
    pub path: String,
    pub additions: usize,
    pub deletions: usize,
}

/// The most background workers Settings may allow at once; the engine streamed 48 agents with every read unslowed.
pub const MAX_BACKGROUND_LIMIT: usize = 64;

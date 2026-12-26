//! What the engine tells its clients as it happens.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::browser::BrowserRecord;
use crate::mcp::server::ServerStatus;
use crate::permission::{Decision, Request as PermissionRequest};
use crate::process::ProcessRecord;
use crate::question::Request as QuestionRequest;
use crate::session::{Message, PartRow, Session, Todo};
use crate::task::TaskRecord;
use crate::usage::Limits;
use crate::workspace::{QueuedPrompt, Workspace};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Idle,
    Running,
}

/// Why a turn moved to another of the provider's accounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SwitchReason {
    /// The account it left reached its usage limit.
    Limit,
    /// An earlier account's usage limit reset, so the turn went back to it.
    Reset,
    /// The account it left has no access to the model on its plan.
    Model,
    /// The account it left refused the conversation under its safety filter.
    Refusal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    #[serde(rename = "workspace.created")]
    WorkspaceCreated { workspace: Workspace },
    /// A workspace was renamed, given an icon, or pointed at another folder.
    #[serde(rename = "workspace.updated")]
    WorkspaceUpdated { workspace: Workspace },
    /// A workspace left the sidebar; its conversations are purged seven days on unless it is added again.
    #[serde(rename = "workspace.removed", rename_all = "camelCase")]
    WorkspaceRemoved { workspace_id: String },
    /// The user put the workspaces in another order: every id, the top one first.
    #[serde(rename = "workspace.reordered")]
    WorkspacesReordered { order: Vec<String> },
    #[serde(rename = "session.created")]
    SessionCreated { session: Session },
    #[serde(rename = "session.updated")]
    SessionUpdated { session: Session },
    #[serde(rename = "session.deleted", rename_all = "camelCase")]
    SessionDeleted { session_id: String },
    #[serde(rename = "session.status", rename_all = "camelCase")]
    SessionStatusChanged { session_id: String, status: SessionStatus },
    /// A turn is waiting to retry a failed request; `running` follows when it tries again.
    #[serde(rename = "session.retry", rename_all = "camelCase")]
    SessionRetry {
        session_id: String,
        attempt: u32,
        message: String,
        next_at: i64,
    },
    #[serde(rename = "message.created")]
    MessageCreated { message: Message },
    #[serde(rename = "message.updated")]
    MessageUpdated { message: Message },
    /// Gone for good, as when a new prompt commits an undo.
    #[serde(rename = "message.removed", rename_all = "camelCase")]
    MessageRemoved { session_id: String, message_id: String },
    #[serde(rename = "part.created")]
    PartCreated { part: PartRow },
    #[serde(rename = "part.updated")]
    PartUpdated { part: PartRow },
    /// Text appended at `offset` UTF-16 units, allowing clients to skip deltas already in their snapshot.
    #[serde(rename = "part.delta", rename_all = "camelCase")]
    PartDelta {
        session_id: String,
        message_id: String,
        part_id: String,
        delta: String,
        offset: usize,
    },
    #[serde(rename = "todo.updated", rename_all = "camelCase")]
    TodoUpdated { session_id: String, todos: Vec<Todo> },
    #[serde(rename = "permission.asked")]
    PermissionAsked { request: PermissionRequest },
    #[serde(rename = "permission.replied", rename_all = "camelCase")]
    PermissionReplied {
        request_id: String,
        session_id: String,
        decision: Decision,
    },
    /// The model catalog was refreshed; clients reload `/providers`.
    #[serde(rename = "catalog.updated")]
    CatalogUpdated {},
    /// The plugins were loaded again and their grammars changed; clients reload `/grammars`.
    #[serde(rename = "grammars.updated")]
    GrammarsUpdated {},
    /// An account reported how much of its subscription's usage it has spent.
    #[serde(rename = "provider.limits")]
    ProviderLimits {
        provider: String,
        account: String,
        limits: Limits,
    },
    /// A turn moved to another of the provider's accounts: the one it used reached its usage limit
    /// (`limited`), or one earlier in the order can be used again.
    #[serde(rename = "provider.switched", rename_all = "camelCase")]
    ProviderSwitched {
        session_id: String,
        provider: String,
        from: String,
        to: String,
        /// The new account's name, if it has one; else `position`, counted from 1, names it.
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        position: usize,
        reason: SwitchReason,
    },
    /// No account can run the Fast model now, so the turn runs its normal speed. `ultra`: a sign-in is on Max 20x,
    /// whose monthly API credits a Fast mode key from the linked Console organization can spend.
    #[serde(rename = "provider.slowed", rename_all = "camelCase")]
    ProviderSlowed {
        session_id: String,
        provider: String,
        ultra: bool,
    },
    #[serde(rename = "mcp.updated")]
    McpUpdated { server: ServerStatus },
    #[serde(rename = "mcp.removed")]
    McpRemoved { name: String },
    #[serde(rename = "question.asked")]
    QuestionAsked { request: QuestionRequest },
    #[serde(rename = "question.replied", rename_all = "camelCase")]
    QuestionReplied { request_id: String, session_id: String },
    /// A background process started, printed a new last line, or ended.
    #[serde(rename = "process.updated")]
    ProcessUpdated { process: ProcessRecord },
    /// A conversation's browser started, its tabs changed, or it ended.
    #[serde(rename = "browser.updated")]
    BrowserUpdated { browser: BrowserRecord },
    /// A session's queue of prompts waiting for its turn to end changed; carries the whole queue.
    #[serde(rename = "queue.updated", rename_all = "camelCase")]
    QueueUpdated {
        session_id: String,
        queued: Vec<QueuedPrompt>,
    },
    /// A worker was launched, started, ended, or its result reached its parent.
    #[serde(rename = "task.updated")]
    TaskUpdated { task: TaskRecord },
    /// A plugin has something to tell the user; `tone` is info, success, warning or error.
    #[serde(rename = "plugin.notice")]
    PluginNotice {
        plugin: String,
        title: String,
        body: String,
        tone: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Envelope {
    pub seq: u64,
    #[serde(flatten)]
    pub event: Event,
}

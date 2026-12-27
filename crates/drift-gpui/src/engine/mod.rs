//! The only code that talks to the engine. Requests and the event socket go through a [`Transport`]: the engine
//! linked into this process, or one on another computer, with the same API either way.

mod settings;
mod voice;

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use drift_types::api::providers::{
    AccountChangeBody, AccountOrderBody, ApiKeyBody, OAuthFinishBody, OAuthMode, OAuthStartBody, OAuthStarted,
    ProviderStatus,
};
use drift_types::api::sessions::{
    Aborted, CommandBody, ExportBody, ForkBody, ImportBody, MoveBody, Moved, NewSessionBody, PatchSession,
    RetryModelBody, RevertBody, SpawnBody, SubagentBody,
};
use drift_types::api::{
    AnswerBody, AsideAnswer, AsideBody, BlobImage, ErrorBody, Folders, FrontBody, LocalServer, LocalServerInput,
    NewWorkspace, PageStill, ProcessOutput, WorkspaceOrderBody, WorkspacePatch,
};
use drift_types::browser::{BrowserRecord, ViewInput};
use drift_types::config::WorkspaceConfig;
use drift_types::permission::{Reply, ReplyBody, Request as PermissionRequest};
use drift_types::process::ProcessRecord;
use drift_types::question::Request as QuestionRequest;
use drift_types::session::backup::{Backup, Restored};
use drift_types::session::compaction::ModelChoice;
use drift_types::session::revert::Undone;
use drift_types::session::review::{GitSource, Review, ReviewRefs};
use drift_types::session::{MessageWithParts, ModelRef, Session, Todo};
use drift_types::task::TaskRecord;
use drift_types::turn::{Prompt, Receipt};
use drift_types::usage::AccountUsage;
use drift_types::workspace::{QueuedPrompt, RemovedWorkspace, SearchHit, Workspace};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::mpsc;

pub use drift_types::api::{Control, Frame};
pub use drift_types::browser::ViewOut;
pub use http::Method;

pub type Pending<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// What a route answered: its status, and its body whole.
pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
}

/// This end of an event socket; dropping it closes the socket.
pub struct Socket {
    pub frames: mpsc::Receiver<Frame>,
    _open: Box<dyn Any + Send>,
}

impl Socket {
    /// A socket that stays open until `open` is dropped.
    pub fn new(frames: mpsc::Receiver<Frame>, open: impl Any + Send) -> Self {
        Self {
            frames,
            _open: Box::new(open),
        }
    }
}

/// A pane's end of a browser view; dropping it stops watching.
pub struct View {
    pub out: mpsc::Receiver<ViewOut>,
    pub inputs: mpsc::UnboundedSender<ViewInput>,
}

pub trait Transport: Send + Sync + 'static {
    /// One request to `path`, query included, with a JSON `body`; `Err` when the engine cannot be reached.
    fn request(&self, method: Method, path: String, body: Option<Vec<u8>>) -> Pending<Result<Answer, String>>;

    /// An event socket: a hello, what `cursor` missed, then every event as it happens.
    fn events(&self, cursor: Option<u64>) -> Socket;

    /// The conversation's browser as its pane watches and drives it; `None` when it has none running.
    fn browser_view(&self, session_id: &str) -> Option<View>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Unreachable(String),
    /// The engine said no: its status, and the code and message it gave.
    Refused {
        status: u16,
        code: String,
        message: String,
    },
    /// An answer that is not the shape this build expects.
    Unreadable(String),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(why) => write!(formatter, "the engine could not be reached: {why}"),
            Self::Refused { message, .. } => write!(formatter, "{message}"),
            Self::Unreadable(why) => write!(formatter, "the engine's answer could not be read: {why}"),
        }
    }
}

#[derive(Clone)]
pub struct Client(Arc<dyn Transport>);

impl Client {
    pub fn new(transport: impl Transport) -> Self {
        Self(Arc::new(transport))
    }

    pub fn events(&self, cursor: Option<u64>) -> Socket {
        self.0.events(cursor)
    }

    pub fn browser_view(&self, session_id: &str) -> Option<View> {
        self.0.browser_view(session_id)
    }

    /// The conversation's browser, or none when it has none running.
    pub async fn browser(&self, session_id: &str) -> Result<Option<BrowserRecord>, Error> {
        self.get(format!("/sessions/{}/browser", encoded(session_id))).await
    }

    pub async fn start_browser(&self, session_id: &str) -> Result<BrowserRecord, Error> {
        self.post(format!("/sessions/{}/browser", encoded(session_id)), &())
            .await
    }

    pub async fn stop_browser(&self, session_id: &str) -> Result<BrowserRecord, Error> {
        self.post(format!("/sessions/{}/browser/stop", encoded(session_id)), &())
            .await
    }

    /// What a route answers with, as it is.
    async fn bytes(&self, method: Method, path: String, body: Option<Vec<u8>>) -> Result<Vec<u8>, Error> {
        let answer = self.0.request(method, path, body).await.map_err(Error::Unreachable)?;
        match (200..300).contains(&answer.status) {
            true => Ok(answer.body),
            false => Err(refusal(&answer)),
        }
    }

    async fn send<T: DeserializeOwned>(&self, method: Method, path: String, body: Option<Vec<u8>>) -> Result<T, Error> {
        let answer = self.bytes(method, path, body).await?;
        // A route with nothing to say answers with no body, which reads as `()`.
        let body: &[u8] = if answer.is_empty() { b"null" } else { &answer };

        serde_json::from_slice(body).map_err(|error| Error::Unreadable(error.to_string()))
    }

    async fn get<T: DeserializeOwned>(&self, path: String) -> Result<T, Error> {
        self.send(Method::GET, path, None).await
    }

    async fn post<T: DeserializeOwned>(&self, path: String, body: &impl Serialize) -> Result<T, Error> {
        let body = serde_json::to_vec(body).map_err(|error| Error::Unreadable(error.to_string()))?;
        self.send(Method::POST, path, Some(body)).await
    }

    async fn put<T: DeserializeOwned>(&self, path: String, body: &impl Serialize) -> Result<T, Error> {
        let body = serde_json::to_vec(body).map_err(|error| Error::Unreadable(error.to_string()))?;
        self.send(Method::PUT, path, Some(body)).await
    }

    async fn patch<T: DeserializeOwned>(&self, path: String, body: &impl Serialize) -> Result<T, Error> {
        let body = serde_json::to_vec(body).map_err(|error| Error::Unreadable(error.to_string()))?;
        self.send(Method::PATCH, path, Some(body)).await
    }

    pub async fn workspaces(&self) -> Result<Vec<Workspace>, Error> {
        self.get("/workspaces".into()).await
    }

    /// Adds the folder at `path` as a workspace named `name`; one already added comes back as it is.
    pub async fn add_workspace(&self, path: String, name: String) -> Result<Workspace, Error> {
        let body = NewWorkspace {
            path,
            name,
            icon: String::new(),
        };
        self.post("/workspaces".into(), &body).await
    }

    /// Workspaces off the sidebar whose conversations are not yet purged, most recently removed first.
    pub async fn removed_workspaces(&self) -> Result<Vec<RemovedWorkspace>, Error> {
        self.get("/workspaces/removed".into()).await
    }

    /// Archives a conversation, or brings it back: archived, it leaves the sidebar and is removed for good after
    /// seven days.
    pub async fn archive(&self, session_id: &str, archived: bool) -> Result<Session, Error> {
        let body = PatchSession {
            archived: Some(archived),
            ..Default::default()
        };
        self.patch(format!("/sessions/{}", encoded(session_id)), &body).await
    }

    /// Every archived conversation of every workspace, newest first, subagents' left out.
    pub async fn archived_sessions(&self) -> Result<Vec<Session>, Error> {
        self.every("archived=true&subagents=active").await
    }

    pub async fn rename(&self, session_id: &str, title: String) -> Result<Session, Error> {
        let body = PatchSession {
            title: Some(title),
            ..Default::default()
        };
        self.patch(format!("/sessions/{}", encoded(session_id)), &body).await
    }

    /// Has a conversation's calls run without asking, or ask again.
    pub async fn set_auto_accept(&self, session_id: &str, on: bool) -> Result<Session, Error> {
        let body = PatchSession {
            auto_accept: Some(on),
            ..Default::default()
        };
        self.patch(format!("/sessions/{}", encoded(session_id)), &body).await
    }

    /// Moves a conversation and its subagents to another workspace; refused while any of them runs.
    pub async fn move_session(&self, session_id: &str, workspace_id: &str) -> Result<Moved, Error> {
        let body = MoveBody {
            workspace_id: workspace_id.into(),
        };
        self.post(format!("/sessions/{}/move", encoded(session_id)), &body)
            .await
    }

    /// The conversations, with their subagents, as one backup file's contents.
    pub async fn export(&self, ids: Vec<String>) -> Result<Backup, Error> {
        self.post("/sessions/export".into(), &ExportBody { ids }).await
    }

    /// Restores a backup into a workspace; conversations already there are skipped.
    pub async fn import(&self, workspace_id: &str, backup: Backup) -> Result<Restored, Error> {
        let body = ImportBody {
            workspace_id: workspace_id.into(),
            backup,
        };
        self.post("/sessions/import".into(), &body).await
    }

    pub async fn edit_workspace(&self, workspace_id: &str, patch: &WorkspacePatch) -> Result<Workspace, Error> {
        self.patch(format!("/workspaces/{}", encoded(workspace_id)), patch)
            .await
    }

    /// Takes a workspace off the sidebar; its conversations are purged seven days on unless it is added again.
    pub async fn remove_workspace(&self, workspace_id: &str) -> Result<(), Error> {
        self.send(Method::DELETE, format!("/workspaces/{}", encoded(workspace_id)), None)
            .await
    }

    pub async fn reorder_workspaces(&self, order: Vec<String>) -> Result<(), Error> {
        self.put("/workspaces/order".into(), &WorkspaceOrderBody { order })
            .await
    }

    /// A workspace's conversations, newest first: the user's own and the subagents still at work.
    pub async fn sessions(&self, workspace_id: &str, limit: usize) -> Result<Vec<Session>, Error> {
        let workspace = encoded(workspace_id);
        self.get(format!(
            "/sessions?workspace={workspace}&limit={limit}&subagents=active"
        ))
        .await
    }

    /// Every live conversation of a workspace, its own and its spawned threads, read a page at a time.
    pub async fn every_session(&self, workspace_id: &str) -> Result<Vec<Session>, Error> {
        self.every(&format!("workspace={}", encoded(workspace_id))).await
    }

    /// Every conversation the session list's `filter` holds, read a page at a time.
    async fn every(&self, filter: &str) -> Result<Vec<Session>, Error> {
        const PAGE: usize = 200;
        let mut every: Vec<Session> = Vec::new();
        loop {
            let before = every
                .last()
                .map_or_else(String::new, |last| format!("&before={}", encoded(&last.id)));
            let page: Vec<Session> = self.get(format!("/sessions?{filter}&limit={PAGE}{before}")).await?;
            let full = page.len() == PAGE;
            every.extend(page);
            if !full {
                return Ok(every);
            }
        }
    }

    /// The newest `limit` messages, or those before `before`.
    pub async fn messages(
        &self,
        session_id: &str,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MessageWithParts>, Error> {
        let before = before.map_or_else(String::new, |id| format!("&before={}", encoded(id)));
        self.get(format!(
            "/sessions/{}/messages?limit={limit}{before}",
            encoded(session_id)
        ))
        .await
    }

    /// The conversations `parent_id` launched or spawned, newest first.
    pub async fn children(&self, parent_id: &str) -> Result<Vec<Session>, Error> {
        self.get(format!("/sessions?parent={}&limit=200", encoded(parent_id)))
            .await
    }

    /// Every worker a conversation launched, oldest first, each without its result.
    pub async fn tasks(&self, session_id: &str) -> Result<Vec<TaskRecord>, Error> {
        self.get(format!("/sessions/{}/tasks", encoded(session_id))).await
    }

    pub async fn processes(&self, session_id: &str) -> Result<Vec<ProcessRecord>, Error> {
        self.get(format!("/sessions/{}/processes", encoded(session_id))).await
    }

    /// A picture a tool call returned, by the hash its metadata names.
    pub async fn blob(&self, hash: &str) -> Result<BlobImage, Error> {
        self.get(format!("/blobs/{}", encoded(hash))).await
    }

    /// Stops a background command and everything it started.
    pub async fn stop_process(&self, process_id: &str) -> Result<ProcessRecord, Error> {
        self.post(format!("/processes/{}/stop", encoded(process_id)), &()).await
    }

    /// What the turn started by prompt `message` changed, each file from before its first change to after its last.
    pub async fn review_turn(&self, session_id: &str, message_id: &str) -> Result<Review, Error> {
        let path = format!("/sessions/{}/review/{}", encoded(session_id), encoded(message_id));
        self.get(path).await
    }

    /// The workspace against `HEAD`, a branch or a commit, or named files as they are.
    pub async fn review_workspace(
        &self,
        workspace_id: &str,
        source: GitSource,
        target: Option<&str>,
    ) -> Result<Review, Error> {
        let source = match source {
            GitSource::Uncommitted => "uncommitted",
            GitSource::Branch => "branch",
            GitSource::Commit => "commit",
            GitSource::Files => "files",
        };
        let target = target.map_or_else(String::new, |target| format!("&target={}", encoded(target)));
        self.get(format!(
            "/workspaces/{}/review?source={source}{target}",
            encoded(workspace_id)
        ))
        .await
    }

    pub async fn review_refs(&self, workspace_id: &str) -> Result<ReviewRefs, Error> {
        self.get(format!("/workspaces/{}/review/refs", encoded(workspace_id)))
            .await
    }

    /// A process's newest output, at most 64 KB, for its row in the dock.
    pub async fn process_output(&self, process_id: &str) -> Result<String, Error> {
        let read: ProcessOutput = self.get(format!("/processes/{}/output", encoded(process_id))).await?;
        Ok(read.output)
    }

    /// Stops a subagent and what it runs.
    pub async fn abort_task(&self, task_id: &str) -> Result<TaskRecord, Error> {
        self.post(format!("/tasks/{}/abort", encoded(task_id)), &()).await
    }

    pub async fn todos(&self, session_id: &str) -> Result<Vec<Todo>, Error> {
        self.get(format!("/sessions/{}/todos", encoded(session_id))).await
    }

    /// The call the turn waits for goes on in the background and the turn carries on.
    pub async fn to_background(&self, session_id: &str, call_id: &str) -> Result<(), Error> {
        let path = format!(
            "/sessions/{}/calls/{}/background",
            encoded(session_id),
            encoded(call_id)
        );
        self.post(path, &()).await
    }

    /// The running turn waits for this background command or subagent before its next step.
    pub async fn to_front(&self, session_id: &str, front: FrontBody) -> Result<(), Error> {
        self.post(format!("/sessions/{}/front", encoded(session_id)), &front)
            .await
    }

    /// Conversations whose title, then whose text, holds `query`, across every workspace on the sidebar.
    pub async fn search(&self, query: &str) -> Result<Vec<SearchHit>, Error> {
        self.get(format!("/search?query={}", encoded(query))).await
    }

    /// The file at `path` on the engine's computer, refused with `too_large` past `limit` bytes.
    pub async fn file(&self, path: &str, limit: u64) -> Result<Vec<u8>, Error> {
        self.bytes(Method::GET, format!("/file?path={}&limit={limit}", encoded(path)), None)
            .await
    }

    /// An HTML file drawn as a page `width` wide, at `scale` device pixels to each of its own.
    pub async fn draw_page(&self, path: &str, width: f32, scale: f32) -> Result<PageStill, Error> {
        self.get(format!("/file/page?path={}&width={width}&scale={scale}", encoded(path)))
            .await
    }

    /// The folders in the one at `path`, or in the user's own.
    pub async fn folders(&self, path: Option<&str>) -> Result<Folders, Error> {
        self.get(format!("/folders?path={}", encoded(path.unwrap_or_default())))
            .await
    }

    /// Workspace paths matching what follows an `@`, best first; folders end in `/`.
    pub async fn find_files(&self, workspace_id: &str, query: &str, limit: usize) -> Result<Vec<String>, Error> {
        let (workspace, query) = (encoded(workspace_id), encoded(query));
        self.get(format!("/workspaces/{workspace}/files?query={query}&limit={limit}"))
            .await
    }

    /// What a workspace resolves to from the user's and the project's files: its agents, commands and rules.
    pub async fn workspace_config(&self, workspace_id: &str) -> Result<WorkspaceConfig, Error> {
        self.get(format!("/workspaces/{}/config", encoded(workspace_id))).await
    }

    /// A new conversation in a workspace, to run as `agent` on `model`; either left out is the workspace's own.
    pub async fn create_session(
        &self,
        workspace_id: &str,
        model: Option<ModelRef>,
        agent: Option<String>,
    ) -> Result<Session, Error> {
        let body = NewSessionBody {
            workspace_id: workspace_id.into(),
            model,
            agent,
            ..Default::default()
        };
        self.post("/sessions".into(), &body).await
    }

    /// The prompts waiting for a conversation's turn to end, first to start first.
    pub async fn queued(&self, session_id: &str) -> Result<Vec<QueuedPrompt>, Error> {
        self.get(format!("/sessions/{}/queue", encoded(session_id))).await
    }

    /// Queues a prompt to start its own turn once the running one ends; with none running it starts now.
    pub async fn queue(&self, session_id: &str, prompt: &Prompt) -> Result<QueuedPrompt, Error> {
        self.post(format!("/sessions/{}/queue", encoded(session_id)), prompt)
            .await
    }

    pub async fn edit_queued(&self, queued_id: &str, prompt: &Prompt) -> Result<(), Error> {
        self.put(format!("/queue/{}", encoded(queued_id)), prompt).await
    }

    pub async fn discard_queued(&self, queued_id: &str) -> Result<(), Error> {
        self.send(Method::DELETE, format!("/queue/{}", encoded(queued_id)), None)
            .await
    }

    /// Sends a queued prompt now: it steers the running turn, or starts one.
    pub async fn send_queued(&self, queued_id: &str) -> Result<Receipt, Error> {
        self.send(Method::POST, format!("/queue/{}/send", encoded(queued_id)), None)
            .await
    }

    /// Starts a turn, or steers the running one.
    pub async fn submit(&self, session_id: &str, prompt: &Prompt) -> Result<Receipt, Error> {
        self.post(format!("/sessions/{}/turns", encoded(session_id)), prompt)
            .await
    }

    /// Stops the turn, its subagents and its background commands.
    pub async fn abort(&self, session_id: &str) -> Result<Aborted, Error> {
        self.post(format!("/sessions/{}/abort", encoded(session_id)), &()).await
    }

    /// Stops the turn alone; its background work runs on and still wakes the conversation.
    pub async fn stop_turn(&self, session_id: &str) -> Result<Aborted, Error> {
        self.post(format!("/sessions/{}/abort?only=turn", encoded(session_id)), &())
            .await
    }

    /// Undoes the conversation back to the prompt `message_id`, and its files unless `keep_files`.
    pub async fn revert(&self, session_id: &str, message_id: &str, keep_files: bool) -> Result<Undone, Error> {
        let body = RevertBody {
            message_id: message_id.into(),
            keep_files,
        };
        self.post(format!("/sessions/{}/revert", encoded(session_id)), &body)
            .await
    }

    /// Redoes everything an undo hid, files included.
    pub async fn unrevert(&self, session_id: &str) -> Result<Undone, Error> {
        self.post(format!("/sessions/{}/unrevert", encoded(session_id)), &())
            .await
    }

    /// A new conversation holding this one's history through `at_message`, else through its last finished reply.
    pub async fn fork(&self, session_id: &str, at_message: Option<&str>) -> Result<Session, Error> {
        let body = ForkBody {
            at_message: at_message.map(str::to_string),
        };
        self.post(format!("/sessions/{}/fork", encoded(session_id)), &body)
            .await
    }

    /// A thread started from this conversation on `instruction`, running on its own.
    pub async fn spawn(&self, session_id: &str, instruction: &str) -> Result<Session, Error> {
        let body = SpawnBody {
            instruction: instruction.into(),
        };
        self.post(format!("/sessions/{}/spawn", encoded(session_id)), &body)
            .await
    }

    /// Summarises the conversation now, on `choice` where it names a model or level.
    pub async fn compact(&self, session_id: &str, choice: &ModelChoice) -> Result<(), Error> {
        self.post(format!("/sessions/{}/compact", encoded(session_id)), choice)
            .await
    }

    /// Moves a turn waiting to retry onto `model`, at `variant` when given (`Some(None)` for the model's default);
    /// it retries at once.
    pub async fn switch_retry_model(
        &self,
        session_id: &str,
        model: ModelRef,
        variant: Option<Option<String>>,
    ) -> Result<(), Error> {
        let body = RetryModelBody { model, variant };
        self.post(format!("/sessions/{}/retry", encoded(session_id)), &body)
            .await
    }

    /// Asks the conversation's model a side question on what it holds; neither is saved to the conversation.
    pub async fn ask_aside(&self, session_id: &str, question: &str) -> Result<AsideAnswer, Error> {
        let body = AsideBody {
            question: question.into(),
        };
        self.post(format!("/sessions/{}/aside", encoded(session_id)), &body)
            .await
    }

    /// Starts the user's own subagent from what was typed after `/subagent`: `[seq|async] [model] <prompt>`.
    pub async fn start_subagent(&self, session_id: &str, arguments: &str) -> Result<(), Error> {
        let body = SubagentBody {
            arguments: arguments.into(),
        };
        let _: serde::de::IgnoredAny = self
            .post(format!("/sessions/{}/subagent", encoded(session_id)), &body)
            .await?;
        Ok(())
    }

    pub async fn set_ultra(&self, session_id: &str, on: bool) -> Result<Session, Error> {
        let body = PatchSession {
            ultra: Some(on),
            ..Default::default()
        };
        self.patch(format!("/sessions/{}", encoded(session_id)), &body).await
    }

    /// The account the chat uses while it has usage left; none hands it back to the account order.
    pub async fn set_account(&self, session_id: &str, account: Option<String>) -> Result<Session, Error> {
        let body = PatchSession {
            account: Some(account),
            ..Default::default()
        };
        self.patch(format!("/sessions/{}", encoded(session_id)), &body).await
    }

    /// Keeps `count` of the conversation's background subagents working; 0 stops counting.
    pub async fn keep_busy(&self, session_id: &str, count: u8) -> Result<Session, Error> {
        let body = PatchSession {
            keep_busy: Some(count),
            ..Default::default()
        };
        self.patch(format!("/sessions/{}", encoded(session_id)), &body).await
    }

    /// Runs a workspace command: the engine expands it into a prompt and starts a turn with it.
    pub async fn run_command(
        &self,
        session_id: &str,
        name: &str,
        arguments: &str,
        model: Option<ModelRef>,
    ) -> Result<Receipt, Error> {
        let body = CommandBody {
            name: name.into(),
            arguments: arguments.into(),
            model,
        };
        self.post(format!("/sessions/{}/command", encoded(session_id)), &body)
            .await
    }

    /// Every call waiting for the user's leave, oldest first.
    pub async fn permissions(&self) -> Result<Vec<PermissionRequest>, Error> {
        self.get("/permissions".into()).await
    }

    pub async fn reply_permission(&self, request_id: &str, reply: Reply, message: Option<String>) -> Result<(), Error> {
        let body = ReplyBody {
            reply,
            pattern: None,
            message,
        };
        self.post(format!("/permissions/{}/reply", encoded(request_id)), &body)
            .await
    }

    /// Every question waiting for an answer, oldest first.
    pub async fn questions(&self) -> Result<Vec<QuestionRequest>, Error> {
        self.get("/questions".into()).await
    }

    /// One list of chosen labels per question, in order; `None` dismisses the request unanswered.
    pub async fn answer_question(&self, request_id: &str, answers: Option<Vec<Vec<String>>>) -> Result<(), Error> {
        let request = encoded(request_id);
        match answers {
            Some(answers) => {
                self.post(format!("/questions/{request}/reply"), &AnswerBody { answers })
                    .await
            }
            None => self.post(format!("/questions/{request}/reject"), &()).await,
        }
    }

    pub async fn providers(&self) -> Result<Vec<ProviderStatus>, Error> {
        self.get("/providers".into()).await
    }

    pub async fn set_provider_key(&self, provider: &str, key: &str) -> Result<(), Error> {
        let body = ApiKeyBody { key: key.into() };
        self.put(format!("/providers/{}/key", encoded(provider)), &body).await
    }

    /// Signs the provider out of every account and forgets its keys.
    pub async fn disconnect_provider(&self, provider: &str) -> Result<(), Error> {
        self.send(
            Method::DELETE,
            format!("/providers/{}/credentials", encoded(provider)),
            None,
        )
        .await
    }

    pub async fn start_oauth(&self, provider: &str, mode: OAuthMode) -> Result<OAuthStarted, Error> {
        let body = OAuthStartBody { mode };
        self.post(format!("/providers/{}/oauth", encoded(provider)), &body)
            .await
    }

    /// Finishes a sign-in: with the pasted code, or for a flow the engine completes itself, by its `state`.
    pub async fn finish_oauth(&self, provider: &str, input: String, state: Option<String>) -> Result<(), Error> {
        let body = OAuthFinishBody { input, state };
        self.post(format!("/providers/{}/oauth/callback", encoded(provider)), &body)
            .await
    }

    pub async fn reorder_accounts(&self, provider: &str, order: Vec<String>) -> Result<(), Error> {
        let body = AccountOrderBody { order };
        self.put(format!("/providers/{}/accounts", encoded(provider)), &body)
            .await
    }

    pub async fn change_account(&self, provider: &str, account: &str, change: &AccountChangeBody) -> Result<(), Error> {
        let path = format!("/providers/{}/accounts/{}", encoded(provider), encoded(account));
        self.patch(path, change).await
    }

    pub async fn remove_account(&self, provider: &str, account: &str) -> Result<(), Error> {
        let path = format!("/providers/{}/accounts/{}", encoded(provider), encoded(account));
        self.send(Method::DELETE, path, None).await
    }

    /// Where a local server (Ollama, LM Studio) listens and the largest window its models run with.
    pub async fn local_server(&self, provider: &str) -> Result<LocalServer, Error> {
        self.get(format!("/providers/{}/server", encoded(provider))).await
    }

    /// Saves the address and limit; the engine asks the server again before answering.
    pub async fn set_local_server(&self, provider: &str, input: &LocalServerInput) -> Result<LocalServer, Error> {
        self.put(format!("/providers/{}/server", encoded(provider)), input)
            .await
    }

    /// Each account's plan usage; none when the provider reports no plan.
    pub async fn provider_usage(&self, provider: &str) -> Result<Option<Vec<AccountUsage>>, Error> {
        self.get(format!("/providers/{}/usage", encoded(provider))).await
    }
}

fn refusal(answer: &Answer) -> Error {
    let status = answer.status;
    match serde_json::from_slice::<ErrorBody>(&answer.body) {
        Ok(body) => Error::Refused {
            status,
            code: body.code,
            message: body.message,
        },
        // Routes that fail before their handler runs (a body that does not parse) answer in plain text.
        Err(_) => Error::Refused {
            status,
            code: String::new(),
            message: String::from_utf8_lossy(&answer.body).trim().to_string(),
        },
    }
}

/// `value` as one path segment or query value.
fn encoded(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

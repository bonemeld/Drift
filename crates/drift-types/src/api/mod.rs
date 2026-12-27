//! The bodies of requests and answers that belong to no larger subject, and the frames of the event socket.

pub mod mcp;
pub mod providers;
pub mod sessions;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::browser::{BrowserProject, BrowserSettings, Credential};
use crate::config::bundle::BundlePartKind;
use crate::config::registry::RegistrySource;
use crate::event::Envelope;
use crate::imagegen::{ImageGeneration, ImageProvider};
use crate::session::compaction::CompactAt;
use crate::turn::{PromptCache, ProviderOptions};
use crate::voice::VoiceProvider;
use crate::websearch::{SearchProvider, WebSearch};

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AsideBody {
    pub question: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AsideAnswer {
    pub answer: String,
    /// What it cost, which the conversation's total now includes.
    pub cost: f64,
}

/// One background command or subagent of the conversation; exactly one of the two.
#[derive(Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FrontBody {
    pub process_id: Option<String>,
    pub task_id: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AnswerBody {
    /// One list of chosen labels per question, in order.
    pub answers: Vec<Vec<String>>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ProcessOutput {
    /// The newest output, at most 64 KB, with colours and cursor moves taken out.
    pub output: String,
}

/// An HTML file's whole page as it looks without scripts or a network.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PageStill {
    /// The page's size in its own pixels.
    pub width: f64,
    pub height: f64,
    /// The page goes on below what is drawn.
    pub cut: bool,
    /// PNGs in base64, one under another.
    pub slices: Vec<String>,
}

/// A folder of the engine's computer, to pick one from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Folders {
    pub path: String,
    /// The folder it is in; none at a root.
    pub parent: Option<String>,
    /// The names of the folders in it.
    pub folders: Vec<String>,
    /// Where a path can start: each drive, or the one root.
    pub roots: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

/// Everything the server writes to the socket.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum Frame {
    Control(Control),
    Event(Box<Envelope>),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type")]
pub enum Control {
    /// First frame. A client without a cursor, or one that knew another `instance`, hydrates and then trusts events after `seq`.
    #[serde(rename = "hello")]
    Hello {
        version: String,
        instance: String,
        seq: u64,
    },
    /// The cursor was too old to replay: hydrate again, then trust events after `seq`.
    #[serde(rename = "resync")]
    Resync { seq: u64 },
    /// How a `question.reply` sent on this socket ended; only the socket that sent it hears.
    #[serde(rename = "question.result", rename_all = "camelCase")]
    QuestionResult {
        request_id: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ErrorBody>,
    },
}

/// Settings > Image generation: the choice, and each provider with its models and whether it has a key.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenerationState {
    pub settings: ImageGeneration,
    pub providers: Vec<ImageProvider>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageKey {
    pub provider: String,
    /// Empty to remove the saved key.
    pub key: String,
}

/// An image a tool call returned, which its metadata names by hash.
#[derive(Serialize, Deserialize, ToSchema)]
pub struct BlobImage {
    pub mime: String,
    /// Base64.
    pub data: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BundleEnabled {
    pub id: String,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct PartSwitch {
    pub id: String,
    pub kind: BundlePartKind,
    /// The part's name as the bundle lists it; ignored for `programs`.
    #[serde(default)]
    pub name: String,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LspServer {
    pub name: String,
    pub workspace: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LspEnabled {
    pub name: String,
    pub enabled: bool,
    pub workspace: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct NewWorkspace {
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub icon: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceOrderBody {
    /// Every workspace id, the top one first.
    pub order: Vec<String>,
}

/// What a workspace edit changes; a field left out stays as it is.
#[derive(Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkspacePatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A `data:` image URL, or empty for the initials tile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BasePrompt {
    /// `all` (every model, unless its family has its own) or a family: `codex`, `claude`, `gemini`, `default`.
    pub id: String,
    /// Drift's text; empty for `all`, which has none of its own.
    pub default: String,
    /// The user's replacement, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BasePrompts {
    pub prompts: Vec<BasePrompt>,
    /// Follows every base prompt, Drift's or the user's, and cannot be replaced: tools, `<system-reminder>`, the worktree, the answer's shape.
    pub shared: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct PromptBody {
    pub text: String,
}

/// Settings > Voice: the cloud providers and which have a key, shown by its last characters.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VoiceState {
    pub providers: Vec<VoiceProvider>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Transcript {
    pub text: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct VoiceKey {
    pub provider: String,
    pub key: String,
}

/// Settings > Web search: the choice, and every provider with its keys shown by their last characters.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebSearchState {
    pub settings: WebSearch,
    pub providers: Vec<SearchProvider>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchKey {
    /// A built-in provider's id.
    pub provider: String,
    pub key: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct FullKey {
    pub key: String,
}

/// A local server as the engine reaches it.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LocalServer {
    /// Where the engine asks for its models.
    pub address: String,
    /// Where it listens unless the user says otherwise.
    pub default_address: String,
    /// The largest window its models run with, in tokens; absent for each model's full window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_limit: Option<u64>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LocalServerInput {
    /// An http or https address; absent or empty for the default.
    #[serde(default)]
    pub address: Option<String>,
    /// Absent or 0 for each model's full window.
    #[serde(default)]
    pub context_limit: Option<u64>,
}

/// A workspace's browser setup as Settings shows it: its drift.json section and its stored sign-ins.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceBrowser {
    pub project: BrowserProject,
    pub credentials: Vec<Credential>,
}

/// A sign-in to store; a password left out keeps the stored one.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CredentialInput {
    pub user: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub password: Option<String>,
}

/// Where an engine's program is, set by hand; empty goes back to finding it.
#[derive(Serialize, Deserialize, ToSchema)]
pub struct EnginePath {
    pub path: Option<String>,
}

/// Engine-wide preferences the user changes in Settings.
#[derive(Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EngineSettings {
    /// Compact a conversation automatically when it nears its model's context window. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact: Option<bool>,
    /// Where conversations compact: at most 400k tokens and below a price step, near the window, or earlier. Left out
    /// of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_at: Option<CompactAt>,
    /// Compaction points in tokens for single models, by `provider/model`, in place of `compact_at`'s. A PUT replaces
    /// the whole map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_compact: Option<BTreeMap<String, u64>>,
    /// Load the tools of large MCP servers on request with `tool_search`, on models that take deferred tools. Left out of
    /// a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_search: Option<bool>,
    /// Let `task` run subagents in the background. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_tasks: Option<bool>,
    /// How many background subagents run at once, 1 to 64; more wait for a slot. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_task_limit: Option<usize>,
    /// How many levels of subagents a conversation may have, 1 to 3: at 1 only the conversation delegates, above it
    /// its subagents may too, in the foreground. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation_depth: Option<u8>,
    /// How many subagents with each tag `task` gives run at once, 1 to 64 by tag, such as `gpu`; past it, more wait
    /// for one to finish. A PUT replaces the whole map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_tag_limits: Option<BTreeMap<String, usize>>,
    /// Let agents run shell commands in the background and see them with `process`. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_processes: Option<bool>,
    /// A shell command still running at its time limit moves to the background instead of being stopped; only while
    /// background processes are on. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_handoff: Option<bool>,
    /// A subagent may wait on its background command with `wake`, giving up its slot until the command ends; only
    /// while background processes are on. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_wake: Option<bool>,
    /// How long a shell command may run when the model does not say, in milliseconds: a minute to a day, or 0 for no
    /// limit. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_timeout_ms: Option<u64>,
    /// Every session answers its own asks; only a deny rule still refuses. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_accept_all: Option<bool>,
    /// Registries besides the built-in ones, for a team's own plugins, skills and MCP servers. Left out of a PUT, they stay as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_sources: Option<Vec<RegistrySource>>,
    /// Start a turn again after Drift restarts in the middle of it. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_turns: Option<bool>,
    /// A cyber refusal is retried once by sending `.`; refused again, the `.` goes and the refusal stands. Off by
    /// default. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_refusals: Option<bool>,
    /// Prompt cache warming, off by default. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache: Option<PromptCache>,
    /// Each provider's options by provider id. A PUT replaces the providers it names and keeps the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_options: Option<BTreeMap<String, ProviderOptions>>,
    /// The `browser` tool and how its browsers start. Left out of a PUT, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<BrowserSettings>,
}

/// A tool an agent's `tools` list can name, as Settings offers it.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
pub struct ToolName {
    pub name: String,
    /// The MCP server it comes from; none for a built-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PluginEnabled {
    /// The plugin's entry in drift.json.
    pub path: String,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PluginConfig {
    pub path: String,
    pub config: serde_json::Value,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SkillEnabled {
    /// The skill's folder, as listed.
    pub path: String,
    pub enabled: bool,
    /// The workspace the skill belongs to, for one of its own.
    #[serde(default)]
    pub workspace: Option<String>,
}

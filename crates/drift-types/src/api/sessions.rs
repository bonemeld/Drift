//! What conversations are asked to do, and what they answer.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::session::ModelRef;
use crate::session::backup::Backup;

#[derive(Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewSessionBody {
    pub workspace_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub model: Option<ModelRef>,
    /// `build` unless the workspace defines others; see the workspace config.
    #[serde(default)]
    pub agent: Option<String>,
}

#[derive(Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PatchSession {
    pub title: Option<String>,
    pub model: Option<ModelRef>,
    pub agent: Option<String>,
    pub archived: Option<bool>,
    /// Answer this session's asks, and its subagents', except secrets and anything outside the workspace.
    #[serde(default)]
    pub auto_accept: Option<bool>,
    /// Ultra: on every substantive task the conversation orchestrates subagents, cost no object.
    #[serde(default)]
    pub ultra: Option<bool>,
    /// How many of its background subagents the conversation keeps working, 0 to 64; 0 turns it off.
    #[serde(default)]
    pub keep_busy: Option<u8>,
    /// The provider account this chat uses while it has usage left, by account id; null leaves it to the account
    /// order. Left out, it stays as it is.
    #[serde(
        default,
        deserialize_with = "crate::turn::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, nullable = true)]
    pub account: Option<Option<String>>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Aborted {
    pub aborted: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct RetryModelBody {
    pub model: ModelRef,
    /// The variant to retry at, by name: absent keeps the turn's, null asks for the model's default.
    #[serde(
        default,
        deserialize_with = "crate::turn::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, nullable = true)]
    pub variant: Option<Option<String>>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RevertBody {
    /// The prompt to go back to; it and everything after it are hidden.
    pub message_id: String,
    /// Move only the conversation: every file stays as it is now.
    #[serde(default)]
    pub keep_files: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CommandBody {
    pub name: String,
    #[serde(default)]
    pub arguments: String,
    #[serde(default)]
    pub model: Option<ModelRef>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SubagentBody {
    /// What was typed after `/subagent`: `[seq|async] [model] <prompt>`.
    #[serde(default)]
    pub arguments: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SpawnBody {
    /// What the new thread should do; it starts with a copy of this conversation and works out what it needs.
    pub instruction: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ForkBody {
    /// Copy through this message; default is the last finished one, leaving out a turn in flight.
    #[serde(default)]
    pub at_message: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MoveBody {
    pub workspace_id: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Moved {
    /// The session and the subagents that moved with it.
    pub moved: Vec<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportBody {
    pub ids: Vec<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportBody {
    pub workspace_id: String,
    pub backup: Backup,
}

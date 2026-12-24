//! Workspaces, and what the sidebar and search show of their conversations.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::turn::Prompt;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: String,
    pub path: String,
    pub name: String,
    pub icon: String,
    pub last_used: i64,
}

/// A workspace off the sidebar, kept with its conversations until the purge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemovedWorkspace {
    #[serde(flatten)]
    pub workspace: Workspace,
    pub removed_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QueuedPrompt {
    pub id: String,
    pub session_id: String,
    pub prompt: Prompt,
    pub created_at: i64,
    /// Why it could not start a turn; the queue waits until the user edits, sends or discards it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub session_id: String,
    pub workspace_id: String,
    pub title: String,
    pub updated_at: i64,
    pub archived: bool,
    /// For a match in the text: the message it is in, and one line around it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
}

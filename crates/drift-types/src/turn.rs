//! What a client sends to start or steer a turn.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::session::{ModelRef, Part};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub parts: Vec<Part>,
    #[serde(default)]
    pub model: Option<ModelRef>,
    /// The model's reasoning level by variant name: absent keeps the session's, null asks for the model's default.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, nullable = true)]
    pub variant: Option<Option<String>>,
    /// The agent the session runs as from this prompt on; absent keeps the session's. Only a primary agent of the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Client-chosen id; resubmitting with the same id returns the original receipt instead of a second turn.
    #[serde(default)]
    pub submission_id: Option<String>,
    /// Starts the turn in a new worktree named from the prompt's first words. Only for a prompt that starts a
    /// turn: one sent while the session runs is refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worktree: bool,
}

/// A field that is present, even as null, is `Some`; only an absent one stays `None`.
pub fn present<'de, D: serde::Deserializer<'de>>(value: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(value).map(Some)
}

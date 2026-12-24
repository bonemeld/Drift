//! What a client sends to start or steer a turn.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::config::agent::CacheTtl;
use crate::session::{Message, ModelRef, Part, Session};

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

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub session: Session,
    pub message: Message,
}

/// One provider's options, all off by default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderOptions {
    /// Requests keep their prompt cache for an hour instead of five minutes; only on [`HOUR_CACHE_PROVIDERS`].
    pub hour_cache: bool,
}

/// Settings > Execution > Prompt cache, kept by the engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptCache {
    /// Keep an idle conversation's prompt cache warm.
    pub warming: bool,
    /// Minutes between keep-alive requests, 1 to 59.
    pub interval_minutes: u32,
    /// Minutes after the last real request that warming goes on for, at least one interval.
    pub window_minutes: u32,
    /// What a keep-alive request asks; empty takes the default.
    pub prompt: String,
    /// How long a subagent's requests keep their cache, unless its agent says.
    pub subagent: CacheTtl,
}

const DEFAULT_PROMPT: &str = "This is a keep-alive request. Do no work and use no tools. Reply with exactly: OK";
const MAX_MINUTES: u32 = 24 * 60;

impl Default for PromptCache {
    fn default() -> Self {
        Self {
            warming: false,
            interval_minutes: 4,
            window_minutes: 30,
            prompt: String::new(),
            subagent: CacheTtl::Auto,
        }
    }
}

impl PromptCache {
    /// Why the settings cannot be kept, if they cannot.
    pub fn problem(&self) -> Option<&'static str> {
        if !(1..60).contains(&self.interval_minutes) {
            return Some("the interval is 1 to 59 minutes");
        }
        if self.window_minutes < self.interval_minutes || self.window_minutes > MAX_MINUTES {
            return Some("the window is at least one interval and at most a day");
        }

        None
    }

    /// What a keep-alive says.
    pub fn prompt(&self) -> &str {
        Some(self.prompt.trim())
            .filter(|prompt| !prompt.is_empty())
            .unwrap_or(DEFAULT_PROMPT)
    }
}

/// The routes that cache Claude for an hour when asked, at twice the write price: Anthropic's API by key, Bedrock,
/// Vertex and OpenRouter. A Claude subscription caches for an hour whatever its option says.
pub const HOUR_CACHE_PROVIDERS: [&str; 5] = [
    "anthropic",
    "amazon-bedrock",
    "google-vertex-anthropic",
    "google-vertex",
    "openrouter",
];

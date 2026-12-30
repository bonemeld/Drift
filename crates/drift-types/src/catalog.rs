//! Models: what they can do, hold and cost.

mod cost;

pub use cost::{Cost, CostTier};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How a model edits files: what its training makes it good at, decided here and nowhere else.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolProfile {
    Edit,
    ApplyPatch,
    /// Antigravity's own tools, run on Drift's (`tool::antigravity`).
    Antigravity,
}

/// Which base prompt a model gets, the one written for how its family works; decided here and nowhere else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PromptFamily {
    /// OpenAI's GPT-5 generation: exactly the models that edit with `apply_patch`.
    Codex,
    Claude,
    Gemini,
    #[default]
    Default,
}

impl PromptFamily {
    pub const ALL: [PromptFamily; 4] = [Self::Codex, Self::Claude, Self::Gemini, Self::Default];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Default => "default",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Limit {
    pub context: u64,
    pub output: u64,
    /// The most prompt the provider takes, when it is less than the window (gpt-5.4: 922k of 1.05M); 0 when not given.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub input: u64,
    /// Where conversations on this model compact, as `Engine::catalog_view` resolves it from the window and the
    /// user's settings; 0 before that, or for no cap.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub compact: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default)]
    pub attachment: bool,
    /// Whether it reads PDFs sent whole.
    #[serde(default)]
    pub pdf: bool,
    /// What it takes of audio and of video sent whole; none when it takes none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<crate::media::MediaRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<crate::media::MediaRule>,
    #[serde(default)]
    pub temperature: bool,
    #[serde(default)]
    pub release_date: String,
    #[serde(default)]
    pub limit: Limit,
    #[serde(default)]
    pub cost: Cost,
    #[serde(default = "default_profile")]
    pub profile: ToolProfile,
    #[serde(default)]
    pub prompt: PromptFamily,
    /// The reasoning levels the model offers, weakest first; empty when it has none to choose.
    #[serde(default)]
    pub variants: Vec<Variant>,
    /// Set on an entry that runs another model a different way (`<id>-fast`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModelMode>,
    /// Takes a reasoning effort change inside the conversation, so a level switch keeps the prompt cache.
    #[serde(default)]
    pub effort_updates: bool,
    /// Claude features a request may use on this model (`claude_features_for`).
    #[serde(default)]
    pub claude: ClaudeFeatures,
    /// Takes tools defined but kept out of its context until `tool_search` loads them (`tool_search_for`).
    #[serde(default)]
    pub tool_search: bool,
    /// Its tools are nested in one JavaScript `exec` tool, as the Codex model list asks (`code_mode`).
    #[serde(default)]
    pub code_mode: bool,
    /// Takes Responses Lite on a ChatGPT sign-in: tools and instructions as input items.
    #[serde(default)]
    pub responses_lite: bool,
}

/// Of the reply room, what is kept below an input cap; the UI's meter uses the same (`compactionReserveTokens`).
pub const INPUT_RESERVE: u64 = 20_000;
/// The most of a window kept free for a reply; one may be longer while there is more room than that.
pub const MAX_REPLY_TOKENS: u64 = 32_000;

impl Model {
    /// The id the provider is sent for the entry listed under `key`: a mode's base model, else the entry itself.
    pub fn wire<'a>(&'a self, key: &'a str) -> &'a str {
        self.mode.as_ref().map_or(key, |mode| mode.base.as_str())
    }

    /// Reserves the output limit when known, otherwise a quarter of the context window.
    /// Small local models must leave room for the prompt rather than reserve their whole window.
    /// Never reserves more than half a known window or [`MAX_REPLY_TOKENS`].
    pub fn reply_room(&self) -> u64 {
        let room = match (self.limit.output, self.limit.context) {
            (0, 0) => MAX_REPLY_TOKENS,
            (0, context) => context / 4,
            (output, 0) => output,
            (output, context) => output.min(context / 2),
        };
        room.min(MAX_REPLY_TOKENS)
    }

    /// How many tokens a conversation may use before it compacts: under the input cap when the provider
    /// sets one below the window (keeping a margin for the next step), else the window less the reply room,
    /// and never past the user's compaction setting.
    pub fn compaction_point(&self) -> u64 {
        let own = self.own_compaction_point();

        match self.limit.compact {
            0 => own,
            compact => own.min(compact),
        }
    }

    /// The compaction point the window and input cap allow, before any setting of the user's.
    pub fn own_compaction_point(&self) -> u64 {
        let room = self.reply_room();
        match self.limit.input {
            input if input > 0 && input < self.limit.context => input.saturating_sub(room.min(INPUT_RESERVE)),
            _ => self.limit.context.saturating_sub(room),
        }
    }
}

/// Newer Claude request features, by model, after opencode v2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeFeatures {
    /// Engine reminders as `role: "system"` messages in the conversation (Opus 4.8, every Claude 5 or later).
    #[serde(default)]
    pub system_messages: bool,
    /// A thinking block the API no longer accepts is dropped instead of failing the request (Claude 5.1 or later).
    #[serde(default)]
    pub drop_stale_thinking: bool,
}

/// A faster, cheaper or deeper way to run a model (models.dev `experimental.modes`), listed as its own
/// model `<id>-<mode>` as opencode lists it: the base model's id on the wire, with these fields and headers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ModelMode {
    pub name: String,
    /// The model it runs, as the provider names it.
    pub base: String,
    /// Request body fields (`speed`, `service_tier`, `reasoning.mode`), laid over the adapter's own.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub body: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

/// What one reasoning level asks of the provider: an effort its API names, or a thinking token budget.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reasoning {
    Effort { level: String },
    Budget { tokens: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Variant {
    pub name: String,
    #[serde(flatten)]
    pub reasoning: Reasoning,
}

/// Where a route sits among its maker's others, so settings can show them as one provider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ProviderFamily {
    /// The maker's main route, which names the family.
    pub id: String,
    pub name: String,
    /// A coding plan's endpoint rather than pay-as-you-go.
    pub plan: bool,
    pub china: bool,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

fn default_profile() -> ToolProfile {
    ToolProfile::Edit
}

//! When a conversation is summarised, and by which model.

use utoipa::ToSchema;

use crate::session::ModelRef;

/// The model and reasoning level the composer shows for a compaction the user asks for, which may differ from the
/// conversation's own until the next prompt is sent; absent fields keep the conversation's.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelRef>,
    /// The reasoning level by variant name: absent keeps the conversation's, null asks for the model's default.
    #[serde(
        default,
        deserialize_with = "crate::turn::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, nullable = true)]
    pub variant: Option<Option<String>>,
}

/// Where conversations compact, as the user chose it in Settings; each model's point follows from its window and
/// prices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CompactAt {
    /// At most 400k tokens, and below the first context length a provider charges more past.
    #[default]
    Auto,
    /// Only when the model's window is nearly full.
    Later,
    /// At half the automatic point, and never below 100k tokens.
    Earlier,
}

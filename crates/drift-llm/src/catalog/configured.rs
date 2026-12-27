//! Providers and models the user declares in drift.json, as the catalog reads them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A provider the user adds (any OpenAI-compatible server) or re-points (a gateway, a remote LM Studio).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderConfig {
    pub name: Option<String>,
    /// Where its requests go: an OpenAI-compatible `/v1` root for a new provider or LM Studio, Ollama's own root.
    pub base_url: Option<String>,
    /// The environment variable holding its key. A new provider without one takes no key.
    pub api_key_env: Option<String>,
    pub models: BTreeMap<String, ProviderModel>,
    /// The largest window its models run with, in tokens: Ollama allocates memory for the whole window a
    /// request asks for, so a model trained for far more than the machine can hold is kept to this.
    pub context_limit: Option<u64>,
}

/// A model of a user's provider, as the catalog needs it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderModel {
    pub name: Option<String>,
    /// Context window in tokens; 0 when unknown.
    pub context: u64,
    /// Longest reply in tokens; 0 when unknown.
    pub output: u64,
    pub images: bool,
    /// Whether it takes audio as `input_audio`.
    pub audio: bool,
    /// Whether it takes video as `video_url`.
    pub video: bool,
}

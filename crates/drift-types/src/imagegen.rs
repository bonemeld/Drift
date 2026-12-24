//! Image generation: its settings and who can do it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Which pays first for OpenAI images when both can.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Payment {
    /// The ChatGPT sign-in's plan allowance.
    #[default]
    Plan,
    ApiKey,
}

/// Settings > Image generation, kept by the engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageGeneration {
    /// `off`, which removes the tool, or a provider's id.
    pub provider: String,
    /// The provider's image model; empty for its default.
    pub model: String,
    /// The size a call that names none gets: `auto`, a ratio such as `16:9`, or `WIDTHxHEIGHT`.
    pub size: String,
    /// For OpenAI with both a ChatGPT sign-in and an API key: which pays first.
    pub openai_first: Payment,
    /// Each server provider's address, by id; one left out uses its default.
    pub servers: BTreeMap<String, String>,
}

impl Default for ImageGeneration {
    fn default() -> Self {
        Self {
            provider: "off".into(),
            model: String::new(),
            size: "auto".into(),
            openai_first: Payment::Plan,
            servers: BTreeMap::new(),
        }
    }
}

/// A provider as Settings lists it.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageProvider {
    pub id: String,
    pub name: String,
    /// Its image models, the default first.
    pub models: Vec<String>,
    /// The model is typed rather than picked.
    pub typed: bool,
    /// `catalog` (a key under Settings > Providers, or one saved here for images), `key` (saved here) or `server`.
    pub access: String,
    /// The most reference images one call takes.
    pub references: usize,
    /// Whether an API key for it is found.
    pub has_key: bool,
    /// The key saved here, by its last four characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Whether its key comes from the environment instead.
    pub from_environment: bool,
    /// OpenAI only: whether a ChatGPT sign-in can pay for its images.
    pub has_plan: bool,
    /// A server provider's address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Whether it could make an image now.
    pub ready: bool,
}

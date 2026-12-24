//! Language servers and how they are.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LspSource {
    /// One of Drift's own.
    Builtin,
    /// A plugin declares it.
    Plugin,
    /// The user's drift.json adds it.
    Config,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LspState {
    /// drift.json turns it off.
    Off,
    /// Its program is not on PATH (nor in the workspace's `node_modules/.bin`).
    Missing,
    /// Its program is installed; it starts when a file it handles is read.
    Found,
    /// It is running for a project now.
    Running,
    /// A check started it and it answered.
    Works,
    /// It is installed but did not start or answer.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LspStatus {
    /// Its name in drift.json's `lsp`.
    pub name: String,
    /// The language it serves, as people name it.
    pub label: String,
    pub source: LspSource,
    /// The plugin that declares it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    pub extensions: Vec<String>,
    /// The command it starts with, the first of those tried when it has several.
    pub command: String,
    pub state: LspState,
    /// The program that runs, when one is installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Why it did not start or answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The command Install runs, for a missing server whose package manager is here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
    /// The programs an install needs, when none of them is here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// Where its install guide is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guide: Option<String>,
    /// Where it comes from, for a plugin's server with neither an install nor a guide.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

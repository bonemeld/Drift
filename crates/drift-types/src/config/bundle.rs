//! Bundles: plugins, skills, agents, commands and servers installed together.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What a registry entry of kind `bundle` needs to be installed.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallBundle {
    /// Becomes the folder name: letters, digits, `-` and `_` only.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    /// A `.tar.gz` (or Azure DevOps zip) of a pinned commit, over https or through the source.
    pub archive: String,
    /// The plugin's folder inside the archive; empty for its root.
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    /// What the bundle's MCP servers name as `${NAME}`, as the user typed them; one left out drops the header or env entry using it.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    /// The registry source it was listed by; its token and trust apply to the archive.
    #[serde(default)]
    pub registry: Option<String>,
    /// Hex SHA-256 of the archive, checked before anything is unpacked when the registry gives one. Drift's own registry
    /// pins a commit instead, since GitHub does not promise the same archive bytes for it over time.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// The kinds of part a bundle switches one by one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BundlePartKind {
    Skill,
    Command,
    Agent,
    Server,
    /// The programs in `bin/`, on the shell's PATH together.
    Programs,
}

/// One part as the bundle's screen shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BundlePart {
    pub name: String,
    pub description: String,
    /// Its own switch; the bundle's switch still has to be on for it to apply.
    pub enabled: bool,
}

/// An MCP server a bundle brought: its own name and the one Drift saved it under, whose status the MCP list carries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BundleServer {
    pub name: String,
    pub server: String,
    pub enabled: bool,
}

/// An installed bundle with everything it holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub enabled: bool,
    /// Its folder, absolute.
    pub root: String,
    pub skills: Vec<BundlePart>,
    pub commands: Vec<BundlePart>,
    pub agents: Vec<BundlePart>,
    pub servers: Vec<BundleServer>,
    /// The programs in `bin/`, put on the shell's PATH while `programs_enabled`.
    pub programs: Vec<String>,
    pub programs_enabled: bool,
    /// The events its hooks run on in Claude Code; Drift never runs them.
    pub hooks: Vec<String>,
    pub installed_at: i64,
}

//! What `drift.json`, the agents, commands and skills beside it, and the registries they come from describe.

use serde::Deserialize;

pub mod agent;
pub mod bundle;
pub mod command;
pub mod registry;
pub mod skills;

/// What a client reads of a workspace's configuration, of all the engine answers.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceConfig {
    pub agents: Vec<agent::Agent>,
    /// Agents a file turned off, so Settings can turn the user's own back on.
    pub disabled_agents: Vec<agent::DisabledAgent>,
    pub commands: Vec<command::Command>,
    /// Files that could not be read, which stop every turn here.
    #[serde(default)]
    pub problems: Vec<String>,
    /// Settings read and not applied.
    #[serde(default)]
    pub warnings: Vec<String>,
}

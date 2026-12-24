//! An MCP server as it is saved: how to reach it, where it is on, and what it last spoke.

pub mod directory;
pub mod server;

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerConfig {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
        /// Where the server runs; Drift's own directory when unset.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
    /// Streamable HTTP, the current transport.
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        oauth: Option<OAuthClient>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
    /// The older HTTP+SSE transport some servers still speak.
    Sse {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        oauth: Option<OAuthClient>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
}

/// An app registered with the server's authorization server beforehand, for servers Drift cannot register with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OAuthClient {
    pub client_id: String,
    /// A confidential app's secret; never sent to clients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    /// Scopes to ask for; none lets the server's own metadata decide.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
}

impl ServerConfig {
    /// Spoken to over HTTP, so a sign-in can apply.
    pub fn is_remote(&self) -> bool {
        !matches!(self, Self::Stdio { .. })
    }

    /// Where a remote server is, and the app it signs in as when it has one; `None` for stdio.
    pub fn remote(&self) -> Option<(&str, Option<&OAuthClient>)> {
        match self {
            Self::Http { url, oauth, .. } | Self::Sse { url, oauth, .. } => Some((url, oauth.as_ref())),
            Self::Stdio { .. } => None,
        }
    }

    /// How long one tool call may take before it fails; unset, it runs until done or stopped.
    pub fn timeout(&self) -> Option<Duration> {
        let (Self::Stdio { timeout_seconds, .. }
        | Self::Http { timeout_seconds, .. }
        | Self::Sse { timeout_seconds, .. }) = self;
        timeout_seconds.filter(|s| *s > 0).map(Duration::from_secs)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServerRow {
    pub name: String,
    pub config: ServerConfig,
    pub enabled: bool,
    /// The config's identity, secrets included, so a connection knows the definition it serves; never sent to clients.
    #[serde(skip)]
    pub hash: String,
    pub updated_at: i64,
    /// The era it last answered in, so a reconnect skips the probe; a save forgets it.
    #[serde(skip)]
    pub era: Option<Era>,
    /// The user lets read-only agents (plan, explore) use the tools it marks read-only. A save that
    /// changes its definition, env and headers included, takes this back.
    pub read_only_trusted: bool,
    /// Workspaces that chose otherwise than `enabled`, which is the choice everywhere else.
    pub workspaces: Vec<WorkspaceChoice>,
    /// The bundle that brought it; that bundle's state decides its switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
}

/// A workspace's own choice for a server: on there though off elsewhere, or the reverse.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceChoice {
    pub workspace_id: String,
    /// The workspace's folder as stored; matched against a connection's folder, never sent to clients.
    #[serde(skip)]
    pub path: String,
    pub enabled: bool,
}

impl ServerRow {
    /// On somewhere: by its switch, or in a workspace that turned it on.
    pub fn on_anywhere(&self) -> bool {
        self.enabled || self.workspaces.iter().any(|choice| choice.enabled)
    }
}

/// Which generation of MCP a server speaks: 2026-07-28 and later, with no handshake and no session, or the `initialize` handshake before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Era {
    Stateless,
    Legacy,
}

impl Era {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stateless => "stateless",
            Self::Legacy => "legacy",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Stateless, Self::Legacy]
            .into_iter()
            .find(|era| era.as_str() == text)
    }

    pub fn other(self) -> Self {
        match self {
            Self::Stateless => Self::Legacy,
            Self::Legacy => Self::Stateless,
        }
    }
}

//! A server as clients see it, and what they send to change one. Env and header values go in, never out.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::mcp::{Era, WorkspaceChoice};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Disabled,
    Disconnected,
    Connecting,
    Connected,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    #[serde(flatten)]
    pub server: ServerView,
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub tools: Vec<ToolInfo>,
    /// How the engine talks to it.
    pub transport: Transport,
    /// The MCP protocol version the server agreed to; absent until connected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    /// Whether that version is stateless (2026-07-28 on) or the legacy handshake; absent until connected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub era: Option<Era>,
    /// The server refused to connect until the user signs in (`POST /mcp/{name}/signin`).
    pub needs_sign_in: bool,
    /// A sign-in is kept for it (`DELETE /mcp/{name}/signin` forgets it).
    pub signed_in: bool,
    /// Its saved definition does not parse in this build: it can only be saved again or removed.
    pub unreadable: bool,
}

/// The wire a server is spoken to over; a stateless transport will join these.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    Stdio,
    StreamableHttp,
    Sse,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    pub read_only: bool,
}

/// A server as clients see it: every field but the values of its env vars and headers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServerView {
    pub name: String,
    pub config: ServerConfigView,
    pub enabled: bool,
    /// Read-only agents may use the tools it marks read-only; set on save (`PUT /mcp/{name}?readOnlyTrusted=`).
    pub read_only_trusted: bool,
    pub updated_at: i64,
    /// Workspaces where it is on though the switch is off, or off though the switch is on.
    pub workspaces: Vec<WorkspaceChoice>,
    /// The bundle it came with, whose screen holds its switch; none for a server added on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerConfigView {
    Stdio {
        command: String,
        args: Vec<String>,
        /// Names only.
        env: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        #[serde(rename = "timeoutSeconds", skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
    Http {
        url: String,
        /// Names only.
        headers: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        oauth: Option<OAuthView>,
        #[serde(rename = "timeoutSeconds", skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
    Sse {
        url: String,
        /// Names only.
        headers: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        oauth: Option<OAuthView>,
        #[serde(rename = "timeoutSeconds", skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u64>,
    },
}

/// A pre-registered app as clients see it: whether it has a secret, never the secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OAuthView {
    pub client_id: String,
    pub has_secret: bool,
    pub scopes: Vec<String>,
}

/// A pre-registered app as a client sends it: a `null` secret keeps the saved one for the same client id, an empty one clears it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OAuthInput {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub scopes: Vec<String>,
}

/// A config as a client sends it. A `null` value keeps the one saved under that name, so a secret can be kept without being read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerConfigInput {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, Option<String>>,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default, rename = "timeoutSeconds")]
        timeout_seconds: Option<u64>,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, Option<String>>,
        #[serde(default)]
        oauth: Option<OAuthInput>,
        #[serde(default, rename = "timeoutSeconds")]
        timeout_seconds: Option<u64>,
    },
    Sse {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, Option<String>>,
        #[serde(default)]
        oauth: Option<OAuthInput>,
        #[serde(default, rename = "timeoutSeconds")]
        timeout_seconds: Option<u64>,
    },
}

//! Plugin registries: where they are, and what they list.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    /// A WebAssembly component.
    #[default]
    Wasm,
    Skill,
    Skills,
    /// A Claude Code plugin folder whose parts install together.
    Bundle,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFieldKind {
    String,
    List,
    Boolean,
    Number,
    Json,
}

/// A value asked for before a plugin is installed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigField {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: ConfigFieldKind,
    #[serde(default)]
    pub default: Value,
    #[serde(default)]
    pub description: Option<String>,
}

/// A skill, agent or command an entry holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct RegistryPart {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// An MCP server a bundle holds, how it is reached, and the `${NAME}` values it asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct BundledServer {
    pub name: String,
    #[serde(rename = "type", default)]
    pub transport: String,
    #[serde(default, deserialize_with = "listed")]
    pub asks: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct BundleContents {
    #[serde(deserialize_with = "listed")]
    pub skills: Vec<RegistryPart>,
    #[serde(deserialize_with = "listed")]
    pub agents: Vec<RegistryPart>,
    #[serde(deserialize_with = "listed")]
    pub commands: Vec<RegistryPart>,
    #[serde(deserialize_with = "listed")]
    pub servers: Vec<BundledServer>,
    #[serde(deserialize_with = "listed")]
    pub programs: Vec<String>,
    /// Claude Code hook events; listed, never run.
    #[serde(deserialize_with = "listed")]
    pub hooks: Vec<String>,
}

/// One thing a registry offers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RegistryPlugin {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: PluginKind,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    /// Its page.
    #[serde(default)]
    pub source: String,
    /// Its picture's https URL.
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default, deserialize_with = "listed")]
    pub hooks: Vec<String>,
    #[serde(default, deserialize_with = "listed")]
    pub config: Vec<ConfigField>,
    /// The component, its hash and its size in bytes.
    #[serde(default)]
    pub download: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
    /// For skills and bundles: the archive, and the folders in it to keep.
    #[serde(default)]
    pub archive: String,
    #[serde(default, deserialize_with = "listed")]
    pub subdirs: Vec<String>,
    #[serde(default, deserialize_with = "listed")]
    pub skills: Vec<RegistryPart>,
    /// For a bundle: its folder inside the archive, and what that holds.
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub contents: Option<BundleContents>,
    /// The user's source that lists it; none for Drift's own.
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub source_name: Option<String>,
}

/// A registry, or one entry of it, that could not be read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct RegistryFailure {
    pub name: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PluginRegistry {
    pub plugins: Vec<RegistryPlugin>,
    pub failures: Vec<RegistryFailure>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RegistryKind {
    Plugins,
    Mcp,
}

/// How a source is reached.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// A JSON document at a URL; downloads are whatever the document names.
    #[default]
    Url,
    /// A file in a GitHub repository, private ones with a token; downloads under the same repository use the API.
    Github,
    /// A file in an Azure DevOps Git repository, with a PAT; downloads under the same repository use the items API.
    AzureDevops,
    /// A folder on this machine or a share, holding the document and the files it names beside it.
    Folder,
}

/// A registry the user added. Secrets are not here: a token lives in the credential store under the source's id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySource {
    /// Stable, so the token outlives a rename; the engine makes one when a new source has none.
    #[serde(default)]
    #[schema(required)]
    pub id: String,
    pub name: String,
    pub kind: RegistryKind,
    #[serde(default)]
    pub source: SourceKind,
    /// For `url`: the document. For `github` and `azure_devops`: the repository's web URL. For `folder`: the folder.
    pub url: String,
    /// For a repository: the branch, tag or commit; the default branch when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub r#ref: String,
    /// For a repository: the document's path inside it; `registry.json` when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// Whether a token is stored for it; the token itself is never returned.
    #[serde(default)]
    pub has_token: bool,
    /// Plain http is refused unless the user says so for this source.
    #[serde(default)]
    pub allow_http: bool,
    /// An extra root certificate (PEM) trusted for this source's hosts, for an internal CA.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_pem: Option<String>,
}

/// The `/settings` body's view of a source: the same, plus a token to store or clear.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceInput {
    #[serde(flatten)]
    pub source: RegistrySource,
    /// A new token to keep; empty clears it; absent leaves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// A parsed GitHub or Azure DevOps repository web URL.
#[derive(Debug, PartialEq)]
pub struct Repo {
    pub host: String,
    pub owner: String,
    pub project: Option<String>,
    pub name: String,
}

/// `https://github.com/owner/repo[.git][/...]`.
pub fn github_repo(url: &str) -> Option<Repo> {
    let rest = url.trim().strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/').filter(|part| !part.is_empty());
    let owner = parts.next()?;
    let name = parts.next()?.trim_end_matches(".git");
    Some(Repo {
        host: "github.com".into(),
        owner: owner.into(),
        project: None,
        name: name.into(),
    })
}

/// `https://dev.azure.com/org/project/_git/repo` or `https://org.visualstudio.com/project/_git/repo`.
pub fn azure_repo(url: &str) -> Option<Repo> {
    let url = url.trim();
    let (host, rest) = url.strip_prefix("https://").and_then(|rest| rest.split_once('/'))?;
    let mut parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    let git = parts.iter().position(|part| *part == "_git")?;
    let name = parts.get(git + 1)?.to_string();
    parts.truncate(git);
    let (owner, project) = if host == "dev.azure.com" {
        (parts.first()?.to_string(), parts.get(1)?.to_string())
    } else {
        (
            host.strip_suffix(".visualstudio.com")?.to_string(),
            parts.first()?.to_string(),
        )
    };
    Some(Repo {
        host: host.into(),
        owner,
        project: Some(project),
        name,
    })
}

/// A list that may be missing or null.
fn listed<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Vec<T>, D::Error> {
    Option::<Vec<T>>::deserialize(from).map(Option::unwrap_or_default)
}

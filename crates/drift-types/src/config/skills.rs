//! Skills the user has, and packs to install.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

/// What a registry entry of kind `skills` needs to be installed.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallPack {
    /// Becomes the folder name: letters, digits, `-` and `_` only.
    pub id: String,
    pub name: String,
    /// A `.tar.gz` over https, as GitHub's codeload serves one.
    pub archive: String,
    /// Folders inside the archive to keep (after its top-level folder); empty keeps everything.
    #[serde(default)]
    pub subdirs: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    /// Skill folder names to keep; empty keeps every skill the archive holds.
    #[serde(default)]
    pub skills: Vec<String>,
    /// The registry source it was listed by; its token and trust apply to the archive. An empty
    /// `archive` with a repository source means the source's own repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
}

/// One skill the user has, from a pack or their own folders.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserSkill {
    pub name: String,
    pub description: String,
    /// Its folder, absolute.
    pub path: String,
    /// The pack it came from, by id; none for the user's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<String>,
    /// In the workspace (or a parent up to its repository root) rather than the user's own folders.
    #[serde(default)]
    pub workspace: bool,
    pub enabled: bool,
}

/// An installed pack as the API reports it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub archive: String,
    /// The skills it brought, by folder name.
    pub skills: Vec<String>,
    pub installed_at: i64,
}

/// What a registry entry needs to be installed.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Install {
    /// Becomes the file name: letters, digits, `-` and `_` only.
    pub id: String,
    pub url: String,
    /// Hex SHA-256 of the component; the download must match it.
    pub sha256: String,
    #[serde(default)]
    pub config: Value,
    /// The registry source it was listed by, whose token and trust apply to the download; none for Drift's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
}

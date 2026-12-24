//! What a turn or the working tree changed.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Default, Clone, Serialize, Deserialize, ToSchema)]
pub struct Review {
    pub files: Vec<ReviewFile>,
    /// Changed files past the listed ones.
    pub omitted: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReviewFile {
    /// Relative to the workspace with `/` separators, or absolute for a file outside it.
    pub path: String,
    /// The file on this computer, to open it; none when where it lives is unknown.
    pub location: Option<String>,
    pub status: FileStatus,
    pub additions: usize,
    pub deletions: usize,
    pub preview: Preview,
    /// Both versions merged line by line, each line prefixed with ` `, `+` or `-`; empty unless `preview` is `lines`.
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    Deleted,
    Modified,
    /// Shown as it is, for a review of files rather than a change.
    Unchanged,
}

/// Whether the file's lines are listed, and why not.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Preview {
    Lines,
    Binary,
    Large,
    /// Its recorded content is gone, as when the workspace that wrote it was removed.
    Unavailable,
}

/// What a workspace review compares the working tree with.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitSource {
    /// `HEAD`, untracked files included.
    Uncommitted,
    /// Where the current branch left `target`, untracked files included.
    Branch,
    /// Only what commit `target` changed.
    Commit,
    /// The files `target` names, one workspace-relative path a line, as they are on disk; no repository needed.
    Files,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct ReviewRefs {
    /// The workspace is inside a git repository; nothing else is filled in when it is not.
    pub repo: bool,
    /// The checked-out branch; none when detached.
    pub branch: Option<String>,
    /// Local and remote branches other than the checked-out one.
    pub branches: Vec<String>,
    /// The latest commits on `HEAD`, newest first.
    pub commits: Vec<ReviewCommit>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReviewCommit {
    pub id: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    /// Unix seconds.
    pub time: i64,
}

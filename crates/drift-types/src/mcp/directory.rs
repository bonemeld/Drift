//! The public directories of MCP servers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::config::registry::RegistryFailure;

/// A value an entry gives, or asks for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Input {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub is_required: bool,
    pub is_secret: bool,
    /// What the `{name}` placeholders in the value stand for.
    #[schema(no_recursion)]
    pub variables: BTreeMap<String, Input>,
}

impl Input {
    /// What it is for, on one line.
    pub fn about(&self) -> Option<String> {
        let about = one_line(self.description.as_deref()?, 1000);
        (!about.is_empty()).then_some(about)
    }
}

/// An environment variable or a header.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Named {
    pub name: String,
    #[serde(flatten)]
    pub input: Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArgumentKind {
    Named,
    Positional,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Argument {
    #[serde(rename = "type")]
    pub kind: ArgumentKind,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value_hint: String,
    #[serde(default)]
    pub is_repeated: bool,
    #[serde(flatten)]
    pub input: Input,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PackageTransport {
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub transport: PackageTransport,
    /// `npm`, `pypi` or `oci`; Drift cannot run others.
    pub registry_type: String,
    pub identifier: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub runtime_hint: String,
    #[serde(default)]
    pub runtime_arguments: Vec<Argument>,
    #[serde(default)]
    pub package_arguments: Vec<Argument>,
    #[serde(default)]
    pub environment_variables: Vec<Named>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteKind {
    StreamableHttp,
    Sse,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Remote {
    #[serde(rename = "type")]
    pub kind: RemoteKind,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<Named>,
    #[serde(default)]
    pub variables: BTreeMap<String, Input>,
}

/// One server a registry lists.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct DirectoryServer {
    /// `publisher.domain/server`, unique in its registry.
    pub name: String,
    pub title: String,
    pub description: String,
    pub publisher: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Stars on GitHub, when its repository is known there.
    pub stars: u64,
    pub topics: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    /// The user's source that lists it; none for a public registry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    pub packages: Vec<Package>,
    pub remotes: Vec<Remote>,
}

impl DirectoryServer {
    /// What a card calls it.
    pub fn shown_name(&self) -> &str {
        match self.title.is_empty() {
            true => self.name.rsplit('/').next().unwrap_or(&self.name),
            false => &self.title,
        }
    }

    /// The name it installs under: its title when that reads as a name, so tools read `github_create_issue`.
    pub fn install_name(&self) -> String {
        let title = dashed(&self.title);
        if !title.is_empty() && title.len() <= 32 {
            return title;
        }
        let last = self.name.rsplit('/').next().unwrap_or(&self.name);
        let kept = |ch: char| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-';
        last.chars()
            .take(128)
            .map(|ch| if kept(ch) { ch } else { '-' })
            .collect()
    }

    /// How well every word of `query` matches: title first, then name, publisher, topics and description; 0 when a
    /// word matches nothing.
    pub fn score(&self, query: &str) -> u32 {
        let query = query.to_lowercase();
        let title = self.title.to_lowercase();
        let name = self.name.rsplit('/').next().unwrap_or_default().to_lowercase();
        let publisher = self.publisher.to_lowercase();
        let description = self.description.to_lowercase();
        let topics: Vec<String> = self.topics.iter().map(|topic| topic.to_lowercase()).collect();
        let mut score = 0;
        for word in query.split_whitespace() {
            let parts = [
                graded(title == word, title.starts_with(word), (100, 70)),
                graded(false, title.contains(word), (0, 45)),
                graded(
                    name.split(['.', '_', '-']).any(|part| part == word),
                    name.contains(word),
                    (50, 30),
                ),
                graded(publisher == word, publisher.contains(word), (40, 20)),
                graded(
                    topics.iter().any(|topic| topic == word),
                    topics.iter().any(|topic| topic.contains(word)),
                    (25, 12),
                ),
                graded(false, description.contains(word), (0, 10)),
            ];
            match parts.into_iter().max() {
                None | Some(0) => return 0,
                Some(points) => score += points,
            }
        }
        score
    }
}

/// What can be shown before anything is searched for, with whichever registry could not be read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Directory {
    /// The user's own sources' first, then GitHub's most popular.
    pub servers: Vec<DirectoryServer>,
    pub failures: Vec<RegistryFailure>,
}

/// A public registry to search.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Searched {
    Github,
    Official,
}

/// Letters, digits and dashes of `text`, lowercase, with one dash for whatever else was between them.
fn dashed(text: &str) -> String {
    let words = text.split(|ch: char| !ch.is_ascii_alphanumeric());
    let words: Vec<String> = words.filter(|word| !word.is_empty()).map(str::to_lowercase).collect();
    words.join("-")
}

fn graded(exact: bool, partly: bool, (full, part): (u32, u32)) -> u32 {
    match (exact, partly) {
        (true, _) => full,
        (false, true) => part,
        (false, false) => 0,
    }
}

/// `text` on one line, cut at `most` characters.
pub fn one_line(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((at, _)) => format!("{}...", line[..at].trim_end()),
        None => line,
    }
}

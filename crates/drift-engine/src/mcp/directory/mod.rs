//! MCP servers there are to install: the user's own registries, GitHub's and the official one, all in the official
//! format. An entry is anyone's JSON, so a part of it that cannot be read is left out and the rest still shows.

mod install;
#[cfg(test)]
mod install_tests;
mod parse;
mod read;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub use install::{Field, InstallKind, InstallOption, options, preferred};
pub use read::Popular;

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

fn graded(exact: bool, partly: bool, (full, part): (u32, u32)) -> u32 {
    match (exact, partly) {
        (true, _) => full,
        (false, true) => part,
        (false, false) => 0,
    }
}

/// The best matches first, and the most starred where they match alike.
pub fn rank(servers: &mut [DirectoryServer], query: &str) {
    servers.sort_by_cached_key(|server| std::cmp::Reverse((server.score(query), server.stars)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(name: &str, title: &str, description: &str, stars: u64) -> DirectoryServer {
        DirectoryServer {
            name: name.into(),
            title: title.into(),
            description: description.into(),
            publisher: name.split('/').next().unwrap().rsplit('.').next().unwrap().into(),
            stars,
            ..DirectoryServer::default()
        }
    }

    #[test]
    fn title_then_name_then_the_rest_decides_and_stars_break_ties() {
        let mut servers = vec![
            server("io.github.netdata/mcp-server", "Netdata", "Monitoring", 80_000),
            server(
                "io.github.github/github-mcp-server",
                "GitHub",
                "Repos and issues",
                30_000,
            ),
            server("com.acme/browse", "Browser Kit", "Drives a browser", 10),
            DirectoryServer {
                topics: vec!["browser".into()],
                ..server("com.other/tools", "Toolbox", "Includes a browser", 5_000)
            },
        ];
        let found = |servers: &mut Vec<DirectoryServer>, query: &str| -> Vec<String> {
            rank(servers, query);
            let matching = servers
                .iter()
                .filter(|server| query.is_empty() || server.score(query) > 0);
            matching.map(|server| server.title.clone()).collect()
        };
        assert_eq!(found(&mut servers, ""), ["Netdata", "GitHub", "Toolbox", "Browser Kit"]);
        assert_eq!(found(&mut servers, "github"), ["GitHub"]);
        assert_eq!(found(&mut servers, "browser"), ["Browser Kit", "Toolbox"]);
        assert_eq!(found(&mut servers, "Browser kit"), ["Browser Kit"]);
    }

    #[test]
    fn a_server_installs_under_its_title_or_the_end_of_its_name() {
        assert_eq!(
            server("io.github.github/github-mcp-server", "GitHub", "", 0).install_name(),
            "github"
        );
        assert_eq!(server("io.example/docs.v2", "", "", 0).install_name(), "docs-v2");
        let long = "A title that is far too long to be a name";
        assert_eq!(server("io.example/docs", long, "", 0).install_name(), "docs");
    }
}

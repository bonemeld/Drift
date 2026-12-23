//! Reads a registry's document into servers.

use std::collections::HashSet;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{DirectoryServer, Input, Package, Remote};

const OFFICIAL_META: &str = "io.modelcontextprotocol.registry/official";
const PUBLISHER_META: &str = "io.modelcontextprotocol.registry/publisher-provided";
/// An entry lists no more packages, remotes, or topics than this.
const MAX_PARTS: usize = 32;
const MAX_DESCRIPTION: usize = 500;

/// The servers a document lists, each once, without those it calls retired or superseded.
pub(super) fn servers(document: &Value) -> Result<Vec<DirectoryServer>, &'static str> {
    let entries = document["servers"].as_array().ok_or("it lists no servers")?;
    let mut seen = HashSet::new();
    let current = entries.iter().filter(|entry| current(&entry["_meta"][OFFICIAL_META]));
    let read = current.filter_map(|entry| server(entry.get("server").unwrap_or(entry)));
    Ok(read.filter(|server| seen.insert(server.name.clone())).collect())
}

fn current(official: &Value) -> bool {
    let retired = matches!(official["status"].as_str(), Some("deleted" | "deprecated"));
    !retired && official["isLatest"].as_bool() != Some(false)
}

/// `namespace/server`, each of plain letters, digits and a few marks.
fn named(name: &str) -> bool {
    let plain = |text: &str, marks: &str| {
        !text.is_empty() && text.chars().all(|ch| ch.is_ascii_alphanumeric() || marks.contains(ch))
    };
    let parts = name.split_once('/').filter(|_| name.len() <= 200);
    parts.is_some_and(|(space, server)| plain(space, ".-") && plain(server, "._-"))
}

fn server(entry: &Value) -> Option<DirectoryServer> {
    let name = entry["name"].as_str().filter(|name| named(name))?;
    let github = &entry["_meta"][PUBLISHER_META]["github"];
    let text = |value: &Value, most: usize| one_line(value.as_str().unwrap_or_default(), most);
    let title = [&entry["title"], &github["displayName"]].map(|title| text(title, 100));
    let owner = github["nameWithOwner"].as_str().and_then(|full| full.split('/').next());
    let image = [
        &github["preferredImage"],
        &github["ownerAvatarUrl"],
        &entry["icons"][0]["src"],
    ];
    let topics = github["topics"].as_array().into_iter().flatten().take(MAX_PARTS);
    Some(DirectoryServer {
        name: name.to_string(),
        title: title.into_iter().find(|title| !title.is_empty()).unwrap_or_default(),
        description: text(&entry["description"], MAX_DESCRIPTION),
        publisher: owner.unwrap_or_else(|| publisher(name)).to_string(),
        image: image.into_iter().find_map(https),
        stars: github["stargazerCount"].as_u64().unwrap_or_default(),
        topics: topics
            .map(|topic| text(topic, 50))
            .filter(|topic| !topic.is_empty())
            .collect(),
        repository: https(&entry["repository"]["url"]),
        website: https(&entry["websiteUrl"]),
        source_name: None,
        packages: readable::<Package>(&entry["packages"]),
        remotes: readable::<Remote>(&entry["remotes"]),
    })
}

/// Each of a list's entries that can be read; one Drift cannot read leaves the others usable.
fn readable<T: DeserializeOwned>(list: &Value) -> Vec<T> {
    let entries = list.as_array().into_iter().flatten().take(MAX_PARTS);
    entries
        .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
        .collect()
}

/// `text` on one line, cut at `most` characters.
fn one_line(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((at, _)) => format!("{}...", line[..at].trim_end()),
        None => line,
    }
}

/// `io.github.acme/x`, `com.acme/x` and `com.acme.tools/x` are published by acme.
fn publisher(name: &str) -> &str {
    let space = name.split('/').next().unwrap_or(name);
    let parts: Vec<&str> = space.split('.').collect();
    match parts.as_slice() {
        ["io", "github", owner, ..] | [_, owner, ..] | [owner] => owner,
        [] => space,
    }
}

fn https(value: &Value) -> Option<String> {
    let url = value.as_str().filter(|url| url.len() <= 2048)?;
    let parsed = reqwest::Url::parse(url).ok()?;
    (parsed.scheme() == "https").then(|| url.to_string())
}

impl Input {
    /// What it is for, on one line.
    pub fn about(&self) -> Option<String> {
        let about = one_line(self.description.as_deref()?, 1000);
        (!about.is_empty()).then_some(about)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn githubs_listing_is_read_retired_entries_drop_and_one_unreadable_package_costs_only_itself() {
        let document = json!({ "servers": [
            { "server": {
                "name": "microsoft/playwright-mcp", "description": "Automate\nweb browsers", "version": "1",
                "packages": [
                    { "registryType": "npm", "identifier": "@playwright/mcp", "version": "latest", "transport": { "type": "stdio" } },
                    { "registryType": "npm" },
                ],
                "repository": { "url": "https://github.com/microsoft/playwright-mcp" },
                "websiteUrl": "javascript:alert(1)",
                "_meta": { PUBLISHER_META: { "github": {
                    "displayName": "Playwright", "nameWithOwner": "microsoft/playwright-mcp", "stargazerCount": 37751,
                    "preferredImage": "https://avatars.githubusercontent.com/u/1", "topics": ["browser", 4, "testing"],
                } } },
            } },
            { "server": { "name": "io.example/gone" }, "_meta": { OFFICIAL_META: { "status": "deleted" } } },
            { "server": { "name": "io.example/old" }, "_meta": { OFFICIAL_META: { "isLatest": false } } },
            { "server": { "name": "no slash" } },
            { "name": "microsoft/playwright-mcp" },
        ] });
        let servers = servers(&document).unwrap();
        assert_eq!(servers.len(), 1);
        let playwright = &servers[0];
        assert_eq!((playwright.title.as_str(), playwright.stars), ("Playwright", 37751));
        assert_eq!(
            (playwright.publisher.as_str(), playwright.packages.len()),
            ("microsoft", 1)
        );
        assert_eq!(playwright.description, "Automate web browsers");
        assert_eq!(playwright.topics, ["browser", "testing"]);
        assert!(playwright.repository.is_some() && playwright.website.is_none());
        assert!(super::servers(&json!([])).is_err());
    }

    #[test]
    fn a_publisher_is_read_from_the_names_namespace() {
        for name in ["io.github.acme/x", "com.acme/x", "com.acme.tools/x", "acme/x"] {
            assert_eq!(publisher(name), "acme", "{name}");
        }
    }
}

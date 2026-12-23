//! The plugin registries, Drift's own and the user's, read as one list. A registry is anyone's JSON: one that cannot be
//! read is named beside what the others hold, and so is an entry that cannot.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::sources::{RegistryKind, RegistrySource, SourceKind};
use crate::Engine;

const DRIFT_REGISTRY: &str = "https://raw.githubusercontent.com/kylepelham/Drift-Plugins/main/registry.json";
const DRIFT: &str = "Drift";
const KEPT: Duration = Duration::from_secs(10 * 60);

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

/// A list that may be missing or null.
fn listed<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Vec<T>, D::Error> {
    Option::<Vec<T>>::deserialize(from).map(Option::unwrap_or_default)
}

/// The documents read in the last ten minutes, by source id.
#[derive(Default)]
pub struct Documents(Mutex<HashMap<String, (Instant, Value)>>);

impl Documents {
    fn kept(&self, id: &str) -> Option<Value> {
        let held = self.0.lock().unwrap();
        held.get(id)
            .filter(|(at, _)| at.elapsed() < KEPT)
            .map(|(_, document)| document.clone())
    }

    fn keep(&self, id: &str, document: &Value) {
        self.0
            .lock()
            .unwrap()
            .insert(id.to_string(), (Instant::now(), document.clone()));
    }

    /// Sources changed, so what was read from them may no longer be what they say.
    pub fn forget(&self) {
        self.0.lock().unwrap().clear();
    }
}

fn drift_source() -> RegistrySource {
    public_source(DRIFT, DRIFT_REGISTRY.into(), RegistryKind::Plugins)
}

/// A registry anyone can read, which is none of the user's.
pub(crate) fn public_source(name: &str, url: String, kind: RegistryKind) -> RegistrySource {
    RegistrySource {
        id: String::new(),
        name: name.into(),
        kind,
        source: SourceKind::Url,
        url,
        r#ref: String::new(),
        path: String::new(),
        has_token: false,
        allow_http: false,
        ca_pem: None,
    }
}

/// Adds what `source`'s document offers to `registry`; an id already there keeps the entry it has.
fn add(registry: &mut PluginRegistry, source: &RegistrySource, document: Result<Value, String>) {
    let mut fail = |name: String, error: String| registry.failures.push(RegistryFailure { name, error });
    let entries = match document {
        Ok(Value::Object(mut document)) => match document.remove("plugins") {
            Some(Value::Array(entries)) => entries,
            _ => return fail(source.name.clone(), "it lists no plugins".into()),
        },
        Ok(_) => return fail(source.name.clone(), "it lists no plugins".into()),
        Err(error) => return fail(source.name.clone(), error),
    };
    let mut seen: HashSet<String> = registry.plugins.iter().map(|plugin| plugin.id.clone()).collect();
    for entry in entries {
        let id = entry["id"].as_str().unwrap_or("?").to_string();
        match serde_json::from_value::<RegistryPlugin>(entry) {
            Ok(plugin) if !seen.insert(plugin.id.clone()) => {}
            Ok(mut plugin) => {
                let own = !source.id.is_empty();
                plugin.source_id = own.then(|| source.id.clone());
                plugin.source_name = own.then(|| source.name.clone());
                registry.plugins.push(plugin);
            }
            Err(error) => fail(format!("{} / {id}", source.name), error.to_string()),
        }
    }
}

impl Engine {
    pub(crate) async fn registry_document(&self, source: &RegistrySource, fresh: bool) -> Result<Value, String> {
        if let Some(document) = self.registry_documents.kept(&source.id).filter(|_| !fresh) {
            return Ok(document);
        }
        let document = self
            .fetcher()
            .document(source)
            .await
            .map_err(|error| error.to_string())?;
        self.registry_documents.keep(&source.id, &document);
        Ok(document)
    }

    /// Everything the user's plugin sources offer, then Drift's own registry; `fresh` reads them all again.
    pub async fn plugin_registry(&self, fresh: bool) -> PluginRegistry {
        let mut sources = self.registry_sources();
        sources.retain(|source| source.kind == RegistryKind::Plugins);
        sources.push(drift_source());
        let documents = sources.iter().map(|source| self.registry_document(source, fresh));
        let documents = futures_util::future::join_all(documents).await;

        let mut registry = PluginRegistry::default();
        for (source, document) in sources.iter().zip(documents) {
            add(&mut registry, source, document);
        }
        registry
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn mine() -> RegistrySource {
        RegistrySource {
            id: "acme".into(),
            name: "Acme".into(),
            ..drift_source()
        }
    }

    #[test]
    fn the_users_entry_comes_before_drifts_of_the_same_id_and_says_where_it_is_from() {
        let mut registry = PluginRegistry::default();
        let entry = |name: &str| json!({ "id": "guard", "name": name, "sourceId": "forged" });
        add(&mut registry, &mine(), Ok(json!({ "plugins": [entry("Ours")] })));
        add(
            &mut registry,
            &drift_source(),
            Ok(json!({ "plugins": [entry("Theirs"), { "id": "b", "name": "B", "sourceId": "forged" }] })),
        );
        let found: Vec<_> = registry
            .plugins
            .iter()
            .map(|plugin| (plugin.name.as_str(), plugin.source_id.as_deref()))
            .collect();
        assert_eq!(found, [("Ours", Some("acme")), ("B", None)]);
        assert!(registry.failures.is_empty());
    }

    #[test]
    fn a_registry_or_entry_that_cannot_be_read_is_named_and_the_rest_still_show() {
        let mut registry = PluginRegistry::default();
        add(&mut registry, &mine(), Err("timed out".into()));
        add(
            &mut registry,
            &drift_source(),
            Ok(json!({ "plugins": [{ "id": "nameless" }, { "id": "ok", "name": "Ok", "hooks": null }] })),
        );
        add(&mut registry, &mine(), Ok(json!([])));
        let failed: Vec<_> = registry.failures.iter().map(|failure| failure.name.as_str()).collect();
        assert_eq!(failed, ["Acme", "Drift / nameless", "Acme"]);
        assert_eq!(registry.plugins.len(), 1);
    }

    #[test]
    fn a_bundle_missing_lists_reads_them_as_empty() {
        let plugin: RegistryPlugin = serde_json::from_value(json!({
            "id": "tools", "name": "Tools", "kind": "bundle",
            "contents": { "servers": [{ "name": "db", "type": "stdio" }], "hooks": null },
        }))
        .unwrap();
        let contents = plugin.contents.unwrap();
        assert_eq!(contents.servers[0].transport, "stdio");
        assert!(contents.servers[0].asks.is_empty() && contents.skills.is_empty() && contents.hooks.is_empty());
    }

    #[test]
    fn documents_are_kept_until_sources_change() {
        let documents = Documents::default();
        documents.keep("acme", &json!({ "plugins": [] }));
        assert!(documents.kept("acme").is_some());
        documents.forget();
        assert!(documents.kept("acme").is_none());
    }
}

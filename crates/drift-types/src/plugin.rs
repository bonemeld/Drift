//! Plugins, and the settings they declare.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

/// A loaded plugin as the API reports it; `error` set means it is not running.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    pub name: String,
    pub path: String,
    /// Off in Settings: listed, not loaded.
    pub enabled: bool,
    /// Its config object from drift.json, so Settings can show and edit it.
    #[serde(default)]
    pub config: Value,
    /// The host interfaces it imports (`store`, `files`, `process`, `http`, `notify`), `lsp` when Drift starts its language servers, and `tools` when it adds tools.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// What it declares through the `configurable` world; Settings shows a form for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<Setting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    /// Where its value lives in the plugin's config object.
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub kind: SettingKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SettingKind {
    Text {
        default: String,
        placeholder: String,
        multiline: bool,
        secret: bool,
    },
    Number {
        default: Option<f64>,
        min: Option<f64>,
        max: Option<f64>,
        integer: bool,
    },
    Toggle {
        default: bool,
    },
    Choice {
        default: String,
        choices: Vec<Choice>,
    },
    /// A list of strings, a row each.
    Items {
        default: Vec<String>,
        placeholder: String,
        secret: bool,
    },
    /// An object of strings, a row of two fields each.
    #[serde(rename_all = "camelCase")]
    Pairs {
        default: Vec<Pair>,
        key_label: String,
        value_label: String,
        secret_keys: bool,
        secret_values: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Pair {
    pub key: String,
    pub value: String,
}

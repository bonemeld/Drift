//! What this device remembers between runs: the model, agent and level last chosen, and how the sidebar was left.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use drift_types::session::ModelRef;
use drift_types::turn::present;
use serde::{Deserialize, Serialize};

const FILE: &str = "ui.json";

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    pub model: Option<ModelRef>,
    pub agent: Option<String>,
    /// The reasoning level by name: absent when never chosen, null for the model's own default.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub variant: Option<Option<String>>,
    /// The base the window is drawn in, by id.
    pub theme: Option<String>,
    /// Workspaces whose conversations are folded away in the sidebar.
    pub collapsed: BTreeSet<String>,
    /// Workspaces in the order the user dragged them into; one this does not name sits above them.
    pub order: Vec<String>,
    /// The sidebar's width in points, once the user has dragged its edge.
    pub sidebar_width: Option<f32>,
    /// The review panel's width in points, once the user has dragged its edge.
    pub review_width: Option<f32>,
    /// The browser pane's width in points, once the user has dragged its edge.
    pub browser_width: Option<f32>,
    /// The debug dock's width in points, once the user has dragged its edge.
    pub debug_width: Option<f32>,
    /// Day headings between each workspace's conversations.
    pub day_dividers: bool,
    /// Replies show what the model reasoned, folded.
    pub show_reasoning: bool,
    /// Models the user turned on in the model manager, by `provider/model`.
    pub shown_models: Vec<String>,
    /// Models the user turned off.
    pub hidden_models: Vec<String>,
    /// Providers in the order the user dragged them into in the model manager.
    pub provider_order: Vec<String>,
    /// Shortcuts the user changed, by action; none is a shortcut taken away.
    pub keybinds: std::collections::BTreeMap<String, Option<String>>,
    #[serde(skip)]
    path: PathBuf,
}

impl Prefs {
    /// What `data_dir` holds; a file that is missing or cannot be read starts afresh.
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE);
        let saved = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok());
        Self {
            path,
            ..saved.unwrap_or_default()
        }
    }

    /// Changes the preferences and writes them, whole, beside the old file before taking its place.
    pub fn update(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.clone();
        change(self);
        if *self == before {
            return;
        }
        let written = serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::other)
            .and_then(|bytes| {
                let fresh = self.path.with_extension("json.new");
                std::fs::write(&fresh, bytes)?;
                std::fs::rename(&fresh, &self.path)
            });
        if let Err(error) = written {
            eprintln!("drift: preferences not saved: {error}");
        }
    }
}

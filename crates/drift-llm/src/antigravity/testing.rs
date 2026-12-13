//! What a test of a whole conversation on Antigravity needs from outside this crate.

use serde_json::{Value, json};

use super::models::Inventory;
use crate::{Credential, Request};

/// A Google sign-in good for an hour, on `project` when one is given.
pub fn signed_in(project: Option<&str>) -> Credential {
    Credential::OAuth {
        access: "access".into(),
        refresh: "refresh".into(),
        expires_at: drift_base::id::now_ms() + 3_600_000,
        account: project.map(str::to_string),
    }
}

/// The model list as Antigravity answers it.
pub fn model_list() -> Value {
    json!({
        "models": {
            "gemini-4-neon-high": { "displayName": "Gemini 4 Neon (High)", "maxTokens": 1000000, "maxOutputTokens": 262144, "supportsThinking": true },
            "gemini-4-neon-xhigh": { "displayName": "Gemini 4 Neon (XHigh)", "supportsThinking": true },
            "gemini-4-neon-low": { "displayName": "Gemini 4 Neon (Low)", "supportsThinking": true },
            "gemini-4-hydrogen-tiered-high": { "displayName": "Gemini 4 Hydrogen (High)" },
            "gemini-3.8-flash-high": { "displayName": "Gemini 3.8 Flash (High)", "supportsImages": false },
            "gemini-3.5-flash-lite": { "displayName": "Gemini 3.5 Flash Lite" },
            "gemini-pro-orchestrator": { "displayName": "Orchestrator (Carbon)" },
            "gemini-3.1-flash-image": { "displayName": "Image" },
            "gemini-3-flash": { "displayName": "Off", "disabled": true },
            "claude-opus-5-5-high": { "displayName": "Claude Opus 5.5 (High)" },
        },
        "agentModelSorts": [{ "groups": [{ "modelIds": [
            "gemini-4-neon-high", "gemini-4-neon-xhigh", "gemini-4-neon-low", "gemini-pro-orchestrator",
            "gemini-3.8-flash-high", "gemini-3-flash", "claude-opus-5-5-high",
        ] }] }],
        "tieredModelIds": { "flashLite": ["gemini-3.5-flash-lite"], "pro": ["gemini-4-hydrogen-tiered-high"] },
        "groupedModels": { "gemini-4-neon": { "displayName": "Gemini 4 Neon" } },
    })
}

/// Has `inventory` offer `listed` as if it had just fetched it.
pub fn offer(inventory: &Inventory, listed: &Value) {
    inventory.keep(listed, drift_base::id::now_ms());
}

/// The request as it goes to Google for `project`.
pub fn envelope(request: &Request, project: &str) -> Value {
    super::wire::envelope_and_tasks(request, project, 0).0
}

//! The user's per-agent choices from Settings, applied over whatever defines the agent.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde_json::Value;

use super::{Config, parse_model};
use crate::Engine;
use crate::session::types::ModelRef;

const OVERRIDES_KEY: &str = "agentOverrides";
const MAX_OVERRIDES: usize = 128;
const MAX_OVERRIDE_BYTES: usize = 256 * 1024;

/// Each agent's changed fields as Settings saved them, by agent name.
pub type SavedOverrides = BTreeMap<String, Value>;

#[derive(Debug, thiserror::Error)]
pub enum OverrideError {
    #[error("an agent's changes are an object of prompt, model, tools, permissions and variant")]
    NotObject,
    #[error("{0} must be text")]
    NotText(&'static str),
    #[error("tools must list one or more tool names")]
    InvalidTools,
    #[error("{0}")]
    Invalid(String),
    #[error("an agent's changes hold at most {} KB", MAX_OVERRIDE_BYTES / 1024)]
    TooLarge,
    #[error("Drift keeps changes to at most {MAX_OVERRIDES} agents")]
    TooMany,
    #[error(transparent)]
    Store(#[from] rusqlite::Error),
}

/// Refuses what would be ignored when applied, so nothing is saved that does nothing.
fn check(value: &Value) -> Result<(), OverrideError> {
    let fields = value.as_object().ok_or(OverrideError::NotObject)?;
    if value.to_string().len() > MAX_OVERRIDE_BYTES {
        return Err(OverrideError::TooLarge);
    }
    let texts = ["prompt", "model", "variant"];
    if let Some(field) = texts
        .into_iter()
        .find(|field| fields.get(*field).is_some_and(|value| !value.is_string()))
    {
        return Err(OverrideError::NotText(field));
    }
    let names = |tools: &Value| {
        tools
            .as_array()
            .is_some_and(|names| !names.is_empty() && names.iter().all(Value::is_string))
    };
    if fields.get("tools").is_some_and(|tools| !names(tools)) {
        return Err(OverrideError::InvalidTools);
    }
    match AgentOverride::from_json(value).problem {
        Some(problem) => Err(OverrideError::Invalid(problem)),
        None => Ok(()),
    }
}

pub(crate) fn parsed(saved: &SavedOverrides) -> HashMap<String, AgentOverride> {
    saved
        .iter()
        .map(|(name, value)| (name.clone(), AgentOverride::from_json(value)))
        .collect()
}

impl Engine {
    pub fn saved_agent_overrides(&self) -> SavedOverrides {
        self.store.setting(OVERRIDES_KEY).ok().flatten().unwrap_or_default()
    }

    /// Saves what the user changed on agent `name`, or with none puts it back; its next turn follows.
    pub fn save_agent_override(
        self: &Arc<Self>,
        name: &str,
        value: Option<Value>,
    ) -> Result<SavedOverrides, OverrideError> {
        let mut saved = self.saved_agent_overrides();
        match value {
            Some(value) => {
                check(&value)?;
                saved.insert(name.to_string(), value);
            }
            None => {
                saved.remove(name);
            }
        }
        if saved.len() > MAX_OVERRIDES {
            return Err(OverrideError::TooMany);
        }
        self.store.set_setting(OVERRIDES_KEY, &saved)?;
        self.set_agent_overrides(parsed(&saved));
        Ok(saved)
    }
}

/// Exactly what Settings may change on an agent; the engine refuses to store any other field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentOverride {
    pub model: Option<ModelPin>,
    pub prompt: Option<String>,
    /// The tool names it may use. Never empty: on an agent an empty list means every tool, so an override names them.
    pub tools: Option<Vec<String>>,
    pub permissions: Option<Vec<crate::permission::Rule>>,
    pub variant: Option<String>,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModelPin {
    /// Drop any pinned model so the agent inherits its default again.
    Inherit,
    Use(ModelRef),
}

impl AgentOverride {
    /// Reads the stored Settings value: `model` is `provider/model`, or empty to inherit.
    pub fn from_json(value: &Value) -> Self {
        let mut problem = value
            .as_object()
            .and_then(|map| {
                map.keys()
                    .find(|key| !["model", "prompt", "tools", "permissions", "variant"].contains(&key.as_str()))
            })
            .map(|key| format!("unsupported agent control {key}"));

        let model = value
            .get("model")
            .and_then(Value::as_str)
            .map(|model| match parse_model(model) {
                Some(model) => ModelPin::Use(model),
                None => ModelPin::Inherit,
            });
        let prompt = value.get("prompt").and_then(Value::as_str).map(str::to_string);
        let tools = value
            .get("tools")
            .and_then(Value::as_array)
            .map(|tools| {
                tools
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|tools| !tools.is_empty());
        let permissions = value
            .get("permissions")
            .and_then(|value| match serde_json::from_value(value.clone()) {
                Ok(rules) => Some(rules),
                Err(_) => {
                    problem = Some("permissions must be kind/pattern/decision rules".into());
                    None
                }
            });
        let variant = value.get("variant").and_then(Value::as_str).map(str::to_string);
        if value.get("variant").is_some() && variant.is_none() {
            problem = Some("variant must be text".into());
        }

        Self {
            model,
            prompt,
            tools,
            permissions,
            variant,
            problem,
        }
    }
}

impl Config {
    /// Settings win over workspace and built-in definitions; overrides for unknown agents are ignored,
    /// and an invalid one refuses only its own agent.
    pub fn apply_overrides(&mut self, overrides: &HashMap<String, AgentOverride>) {
        for agent in &mut self.agents {
            let Some(chosen) = overrides.get(&agent.name) else {
                continue;
            };
            if let Some(problem) = &chosen.problem {
                agent.problem = Some(format!("its Settings override is invalid ({problem}); fix or reset it"));
                continue;
            }

            match &chosen.model {
                Some(ModelPin::Use(model)) => agent.model = Some(model.clone()),
                Some(ModelPin::Inherit) => agent.model = None,
                None => {}
            }
            if let Some(prompt) = &chosen.prompt {
                agent.prompt = prompt.clone();
            }
            if let Some(tools) = &chosen.tools {
                agent.tools = tools.clone();
            }
            if let Some(permissions) = &chosen.permissions {
                agent.permissions = permissions.clone();
            }
            if let Some(variant) = &chosen.variant {
                agent.variant = (!variant.is_empty()).then(|| variant.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn changes_that_would_do_nothing_are_refused() {
        let refused = |value: Value| check(&value).is_err();
        assert!(refused(json!("build")) && refused(json!({ "temperature": 1 })));
        assert!(refused(json!({ "prompt": 1 })) && refused(json!({ "tools": [] })));
        assert!(refused(json!({ "permissions": [{ "kind": "bash" }] })));
        assert!(!refused(json!({ "model": "", "tools": ["*"], "permissions": [] })));
    }

    #[test]
    fn settings_pin_clear_and_replace_agent_fields() {
        let mut config = Config::load(&crate::platform::temp::test_run().join("drift-no-such-workspace"));
        let overrides = HashMap::from([
            (
                "title".to_string(),
                AgentOverride::from_json(&json!({ "model": "openai/gpt-5-nano" })),
            ),
            (
                "plan".to_string(),
                AgentOverride::from_json(&json!({ "model": "", "prompt": "Plan briefly." })),
            ),
            (
                "summary".to_string(),
                AgentOverride::from_json(&json!({ "model": "openai/gpt-5" })),
            ),
        ]);
        config
            .agents
            .iter_mut()
            .find(|agent| agent.name == "plan")
            .unwrap()
            .model = parse_model("anthropic/claude");
        config.apply_overrides(&overrides);
        assert_eq!(config.agent_model("title"), parse_model("openai/gpt-5-nano"));
        assert_eq!(config.agent_model("plan"), None, "an empty model restores inheritance");
        assert_eq!(config.agent("plan").unwrap().prompt, "Plan briefly.");
        assert!(config.agent("summary").is_none(), "an override never creates an agent");
    }

    #[test]
    fn settings_rules_resolve_like_file_rules_and_keep_their_written_order() {
        use crate::permission::Decision;
        let mut config = Config::load(&crate::platform::temp::test_run().join("drift-no-such-workspace"));
        let written = json!([{ "kind": "bash", "pattern": "*", "decision": "ask" }, { "kind": "bash", "pattern": "git *", "decision": "allow" }]);
        config.apply_overrides(&HashMap::from([(
            "build".to_string(),
            AgentOverride::from_json(&json!({ "permissions": written })),
        )]));
        let policy = config.agent_policy("build");
        assert_eq!(
            policy.explicit(&crate::tool::Ask::new("bash", "git status", "")),
            Some(Decision::Allow),
            "the later rule wins"
        );
        assert_eq!(
            policy.explicit(&crate::tool::Ask::new("bash", "rm x", "")),
            Some(Decision::Ask)
        );
        assert_eq!(
            serde_json::to_value(&config.agent("build").unwrap().permissions).unwrap(),
            written,
            "shown back as written, so a save round-trips"
        );
    }

    #[test]
    fn settings_set_an_agents_tools() {
        let mut config = Config::load(&crate::platform::temp::test_run().join("drift-no-such-workspace"));
        let overrides = HashMap::from([
            (
                "general".to_string(),
                AgentOverride::from_json(&json!({ "tools": ["read", "grep"] })),
            ),
            ("plan".to_string(), AgentOverride::from_json(&json!({ "tools": [] }))),
        ]);
        let plan_before = config.agent("plan").unwrap().clone();
        config.apply_overrides(&overrides);
        assert_eq!(
            config.agent("general").unwrap().tools,
            vec!["read".to_string(), "grep".to_string()]
        );
        let plan = config.agent("plan").unwrap();
        assert_eq!(plan.tools, plan_before.tools, "an empty list changes nothing");
        assert!(plan.read_only, "and plan still only reads");
    }
}

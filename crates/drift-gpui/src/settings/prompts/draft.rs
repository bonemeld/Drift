//! An agent as edited, and the fields that then differ from it, which are all Settings saves.

use drift_types::config::agent::Agent;
use drift_types::permission::Rule;
use serde_json::{Map, Value, json};

use crate::choice;
use crate::settings::rules::RuleList;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Offered {
    #[default]
    All,
    Only,
    Except,
}

#[derive(Clone, Default)]
pub struct Draft {
    pub prompt: String,
    /// `provider/model`, empty to use whatever the conversation does.
    pub model: String,
    /// Empty for the model's own.
    pub variant: String,
    pub offered: Offered,
    /// The tools `offered` is about.
    pub tools: Vec<String>,
    pub rules: RuleList,
}

/// A written rule; one with no pattern is still being typed.
fn written(rule: &Rule) -> bool {
    !rule.pattern.trim().is_empty()
}

impl Draft {
    pub fn of(agent: &Agent) -> Self {
        let named: Vec<&String> = agent.tools.iter().filter(|tool| *tool != "*").collect();
        let without: Vec<String> = named
            .iter()
            .filter_map(|tool| tool.strip_prefix('!'))
            .map(str::to_string)
            .collect();
        let (offered, tools) = match () {
            () if named.is_empty() => (Offered::All, Vec::new()),
            () if without.len() == named.len() => (Offered::Except, without),
            () => {
                let given = named.into_iter().filter(|tool| !tool.starts_with('!'));
                (Offered::Only, given.cloned().collect())
            }
        };
        let mut rules = RuleList::default();
        rules.take(agent.permissions.clone());
        Self {
            prompt: agent.prompt.clone(),
            model: agent.model.as_ref().map(choice::model_id).unwrap_or_default(),
            variant: agent.variant.clone().unwrap_or_default(),
            offered,
            tools,
            rules,
        }
    }

    fn fields(&self) -> Map<String, Value> {
        let tools = match self.offered {
            Offered::All => json!(["*"]),
            Offered::Only => json!(self.tools),
            Offered::Except => self.tools.iter().map(|tool| format!("!{tool}")).collect(),
        };
        let rules: Vec<Rule> = self.rules.edited().into_iter().filter(written).collect();
        let fields = [
            ("prompt", json!(self.prompt)),
            ("model", json!(self.model)),
            ("variant", json!(self.variant)),
            ("tools", tools),
            ("permissions", json!(rules)),
        ];
        fields
            .map(|(key, value)| (key.to_string(), value))
            .into_iter()
            .collect()
    }

    pub fn differs(&self, agent: &Agent) -> bool {
        self.fields() != Self::of(agent).fields()
    }

    /// Whether a list of tools was asked for and none chosen, which cannot be saved.
    pub fn lacks_tools(&self) -> bool {
        self.offered != Offered::All && self.tools.is_empty()
    }

    /// What to save: what was `saved` before, with whatever now differs from `agent`.
    pub fn changes(&self, agent: &Agent, saved: Option<&Value>) -> Value {
        let mut changes = saved.and_then(Value::as_object).cloned().unwrap_or_default();
        let before = Self::of(agent).fields();
        let changed = self
            .fields()
            .into_iter()
            .filter(|(key, value)| before.get(key) != Some(value));
        changes.extend(changed);
        Value::Object(changes)
    }

    pub fn has(&self, tool: &str) -> bool {
        self.tools.iter().any(|held| held.eq_ignore_ascii_case(tool))
    }

    /// Takes all of `tools` out when every one is in, else puts in those that are not.
    pub fn toggle(&mut self, tools: &[String]) {
        if tools.iter().all(|tool| self.has(tool)) {
            self.tools
                .retain(|held| !tools.iter().any(|tool| tool.eq_ignore_ascii_case(held)));
            return;
        }
        for tool in tools {
            if !self.has(tool) {
                self.tools.push(tool.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(more: Value) -> Agent {
        let mut agent = json!({ "name": "plan", "description": "", "prompt": "Plan." });
        agent
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().cloned().unwrap());
        serde_json::from_value(agent).unwrap()
    }

    #[test]
    fn only_what_differs_is_saved_over_what_was() {
        let agent = agent(json!({ "tools": ["!bash"], "variant": "high" }));
        let mut draft = Draft::of(&agent);
        assert!(!draft.differs(&agent));
        assert_eq!(
            (draft.offered, draft.tools.as_slice()),
            (Offered::Except, &["bash".to_string()][..])
        );
        draft.variant.clear();
        draft.offered = Offered::All;
        assert!(draft.differs(&agent));
        let saved = json!({ "prompt": "Plan." });
        assert_eq!(
            draft.changes(&agent, Some(&saved)),
            json!({ "prompt": "Plan.", "variant": "", "tools": ["*"] })
        );
    }

    #[test]
    fn tools_are_toggled_together_whatever_their_case() {
        let mut draft = Draft::of(&agent(json!({ "tools": ["Read"] })));
        let both = ["read".to_string(), "grep".to_string()];
        assert!(draft.has("read"));
        draft.toggle(&both);
        assert_eq!(draft.tools, ["Read", "grep"]);
        draft.toggle(&both);
        assert!(draft.tools.is_empty() && draft.lacks_tools());
    }
}

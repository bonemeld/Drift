//! Which model, agent and level a prompt goes out with: what the conversation picked, else what it last ran
//! with, else what this device last chose.

use drift_types::api::providers::ProviderStatus;
use drift_types::catalog::Model;
use drift_types::config::agent::{Agent, AgentKind};
use drift_types::session::{ModelRef, Session};

use crate::i18n::{t, t_with};
use crate::picker::Item;
use crate::prefs::Prefs;
use crate::tools::agent_label;

/// The picker's id for a model's own default level.
pub const DEFAULT_LEVEL: &str = "default";
/// Whose models are offered first when nothing was chosen, and listed first in the picker.
const PROVIDER_PRIORITY: [&str; 7] = [
    "anthropic",
    "openai",
    "opencode",
    "github-copilot",
    "google",
    "zai",
    "xai",
];
/// Providers that run on this machine, whose context window is not known until a model is loaded.
const LOCAL_PROVIDERS: [&str; 2] = ["ollama", "lmstudio"];
/// A window under this is too small for most tasks, and the picker says so.
const SMALL_CONTEXT: u64 = 16_384;
/// LM Studio models loaded with less than this are not offered.
const LM_STUDIO_MINIMUM_CONTEXT: u64 = 32_768;
/// Models released longer ago than this are left out of the picker unless nothing newer is in their family.
const RECENT_DAYS: i64 = 183;

/// What was picked in the composer for one conversation since this window opened; `None` is "not picked".
#[derive(Clone, Default)]
pub struct Pick {
    pub model: Option<ModelRef>,
    pub agent: Option<String>,
    pub variant: Option<Option<String>>,
}

/// What a prompt sent now would run with.
pub struct Choice {
    /// `None` when no provider is connected.
    pub model: Option<ModelRef>,
    pub agent: String,
    /// The level wanted: `None` never chosen, `Some(None)` the model's default.
    pub variant: Option<Option<String>>,
}

impl Choice {
    pub fn resolve(
        pick: Option<&Pick>,
        session: Option<&Session>,
        prefs: &Prefs,
        providers: &[ProviderStatus],
    ) -> Self {
        let picked = pick.cloned().unwrap_or_default();
        let wanted = picked
            .model
            .or_else(|| session.and_then(|session| session.model.clone()))
            .or_else(|| prefs.model.clone());
        let agent = picked
            .agent
            .or_else(|| session.map(|session| session.agent.clone()))
            .or_else(|| prefs.agent.clone())
            .unwrap_or_else(|| "build".into());
        let variant = picked
            .variant
            .or_else(|| session.map(|session| session.variant.clone()))
            .or_else(|| prefs.variant.clone());

        Self {
            model: usable(wanted, providers),
            agent,
            variant,
        }
    }

    /// The level as the chip names it: one the model offers, else its default.
    pub fn level(&self, providers: &[ProviderStatus]) -> String {
        let offered = self.model.as_ref().and_then(|model| find(providers, model));
        let named = self.variant.clone().flatten();
        named
            .filter(|name| offered.is_some_and(|model| model.variants.iter().any(|variant| variant.name == *name)))
            .unwrap_or_else(|| DEFAULT_LEVEL.into())
    }

    /// The level to send: null for the model's default, absent (the conversation keeps its own) for one this
    /// model does not offer.
    pub fn sendable_level(&self, providers: &[ProviderStatus]) -> Option<Option<String>> {
        match &self.variant {
            Some(None) => Some(None),
            Some(Some(_)) => Some(self.level(providers))
                .filter(|level| level != DEFAULT_LEVEL)
                .map(Some),
            None => None,
        }
    }

    /// The agent to send: absent while it is the conversation's own, which keeps it. A subagent's own agent cannot
    /// be asked for by name.
    pub fn sendable_agent(&self, session: Option<&Session>) -> Option<String> {
        session
            .filter(|session| session.agent != self.agent)
            .map(|_| self.agent.clone())
    }
}

pub fn find<'a>(providers: &'a [ProviderStatus], model: &ModelRef) -> Option<&'a Model> {
    let provider = providers.iter().find(|provider| provider.id == model.provider)?;
    provider.models.get(&model.model)
}

/// `wanted` when a connected provider has it; else the newest model of the first connected provider.
fn usable(wanted: Option<ModelRef>, providers: &[ProviderStatus]) -> Option<ModelRef> {
    let connected = |provider: &&ProviderStatus| provider.connected && !provider.models.is_empty();
    if let Some(wanted) = wanted {
        let held = providers
            .iter()
            .filter(connected)
            .any(|provider| provider.id == wanted.provider && provider.models.contains_key(&wanted.model));
        if held {
            return Some(wanted);
        }
    }
    let first = providers
        .iter()
        .filter(connected)
        .min_by_key(|provider| rank(&provider.id))?;
    let newest = first
        .models
        .values()
        .max_by(|a, b| a.release_date.cmp(&b.release_date))?;

    Some(ModelRef {
        provider: first.id.clone(),
        model: newest.id.clone(),
    })
}

fn rank(provider: &str) -> usize {
    PROVIDER_PRIORITY
        .iter()
        .position(|known| *known == provider)
        .unwrap_or(PROVIDER_PRIORITY.len())
}

/// A model's id in the picker: its provider, a slash, its own id (which may hold slashes of its own).
pub fn model_id(model: &ModelRef) -> String {
    format!("{}/{}", model.provider, model.model)
}

pub fn model_ref(id: &str) -> Option<ModelRef> {
    let (provider, model) = id.split_once('/')?;
    Some(ModelRef {
        provider: provider.into(),
        model: model.into(),
    })
}

/// A connected provider's model as the picker and the model manager list it.
pub struct Offered {
    pub item: Item,
    pub provider: String,
    /// Shown unless the user says otherwise: the newest of its family, or undated.
    pub default: bool,
}

impl Offered {
    pub fn visible(&self, prefs: &Prefs) -> bool {
        let id = &self.item.id;
        prefs.shown_models.contains(id) || (self.default && !prefs.hidden_models.contains(id))
    }
}

/// Connected providers in the order the user dragged them into, the rest after in the usual order.
pub fn provider_order<'a>(providers: &'a [ProviderStatus], prefs: &Prefs) -> Vec<&'a ProviderStatus> {
    let mut connected: Vec<&ProviderStatus> = providers.iter().filter(|provider| provider.connected).collect();
    let placed = |id: &str| prefs.provider_order.iter().position(|known| known == id);
    connected.sort_by(|a, b| {
        let (at_a, at_b) = (placed(&a.id), placed(&b.id));
        at_a.is_none()
            .cmp(&at_b.is_none())
            .then(at_a.cmp(&at_b))
            .then_with(|| rank(&a.id).cmp(&rank(&b.id)))
            .then_with(|| a.name.cmp(&b.name))
    });
    connected
}

/// Every model of every connected provider, newest first within each provider.
pub fn offered(providers: &[ProviderStatus], prefs: &Prefs) -> Vec<Offered> {
    let today = today();
    let mut offered = Vec::new();
    for provider in provider_order(providers, prefs) {
        let mut models: Vec<&Model> = provider
            .models
            .values()
            .filter(|model| provider.id != "lmstudio" || model.limit.context >= LM_STUDIO_MINIMUM_CONTEXT)
            .collect();
        models.sort_by(|a, b| b.release_date.cmp(&a.release_date).then_with(|| a.name.cmp(&b.name)));
        let recent = recent(&models, today);
        offered.extend(models.iter().map(|model| Offered {
            item: Item {
                face: None,
                id: format!("{}/{}", provider.id, model.id),
                label: model.name.clone(),
                detail: model_detail(&provider.id, model),
                group: Some(provider.name.clone()),
                hint: None,
            },
            provider: provider.id.clone(),
            default: recent.contains(&model.id.as_str()),
        }));
    }
    offered
}

/// The models the picker offers: those the user shows, else the recent ones.
pub fn model_items(providers: &[ProviderStatus], prefs: &Prefs) -> Vec<Item> {
    offered(providers, prefs)
        .into_iter()
        .filter(|offered| offered.visible(prefs))
        .map(|offered| offered.item)
        .collect()
}

/// The models offered unless the user says otherwise: the newest of each family if released in the last half
/// year, and any with no release date.
fn recent<'a>(models: &[&'a Model], today: i64) -> Vec<&'a str> {
    let mut shown = Vec::new();
    let mut families: Vec<(&str, &str, i64)> = Vec::new();
    for model in models {
        let Some(released) = days(&model.release_date) else {
            shown.push(model.id.as_str());
            continue;
        };
        if (released - today).abs() >= RECENT_DAYS {
            continue;
        }
        match families.iter_mut().find(|(family, _, _)| *family == model.family) {
            Some(newest) if released > newest.2 => *newest = (&model.family, &model.id, released),
            Some(_) => {}
            None => families.push((&model.family, &model.id, released)),
        }
    }
    shown.extend(families.into_iter().map(|(_, id, _)| id));
    shown
}

fn today() -> i64 {
    crate::clock::now_ms() / 86_400_000
}

/// Days since 1970 of a `YYYY-MM-DD` date; `None` for anything else.
pub fn days(date: &str) -> Option<i64> {
    let mut parts = date.splitn(3, '-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    // Howard Hinnant's days-from-civil, with the year starting in March so a leap day falls at its end.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    Some(era * 146_097 + day_of_era - 719_468)
}

/// The picker's line under a model: a small or unknown window is warned about, and LM Studio shows its loaded one.
fn model_detail(provider: &str, model: &Model) -> Option<String> {
    let context = model.limit.context;
    let size = context_size(context);
    if context > 0 && context < SMALL_CONTEXT {
        return Some(t_with("drift.model.smallContext", &[("size", &size)]));
    }
    if context == 0 && LOCAL_PROVIDERS.contains(&provider) {
        return Some(t("drift.model.unknownContext").into());
    }
    (provider == "lmstudio").then(|| t_with("drift.model.lmStudioContext", &[("model", &model.id), ("size", &size)]))
}

fn context_size(tokens: u64) -> String {
    match (tokens < 1024, tokens % 1024) {
        (true, _) => tokens.to_string(),
        (false, 0) => format!("{}K", tokens / 1024),
        (false, _) => format!("{:.1}K", tokens as f64 / 1024.),
    }
}

/// How Codex's model list names two modes among a model's levels: Ultra is Extra high with subagents on every task,
/// which Drift's own Ultra does at any level, and Persistent works on until its goal is met.
pub const ULTRA: &str = "ultra";
pub const PERSISTENT: &str = "persistent";

/// The model's own default, then each level it offers; its modes are switches below them.
pub fn level_items(model: Option<&Model>) -> Vec<Item> {
    let default = Item {
        id: DEFAULT_LEVEL.into(),
        label: t("common.default").into(),
        ..Default::default()
    };
    let levels = model.into_iter().flat_map(|model| &model.variants);
    let levels = levels.filter(|variant| ![ULTRA, PERSISTENT].contains(&variant.name.as_str()));
    let offered = levels.map(|variant| Item {
        id: variant.name.clone(),
        label: level_label(&variant.name),
        ..Default::default()
    });
    std::iter::once(default).chain(offered).collect()
}

/// A model's name without its maker's before it, where a phone's composer has no room: "Opus 5.6". One whose rest is
/// only a version ("Gemini 3 Pro") stays whole.
pub fn brief_model(name: &str) -> &str {
    let Some((maker, rest)) = name.split_once(' ') else {
        return name;
    };
    let whole =
        maker.contains(|c: char| c.is_ascii_digit()) || !rest.contains(' ') || !rest.starts_with(char::is_alphabetic);
    if whole { name } else { rest }
}

/// A level as a phone's composer says it.
pub fn brief_level(name: &str) -> String {
    match name {
        "xhigh" => name.into(),
        _ => level_label(name),
    }
}

pub fn level_label(name: &str) -> String {
    let key = match name.to_lowercase().as_str() {
        "none" => "drift.reasoning.level.none",
        "thinking" => "drift.reasoning.level.thinking",
        "minimal" => "drift.reasoning.level.minimal",
        "low" => "drift.reasoning.level.low",
        "medium" => "drift.reasoning.level.medium",
        "high" => "drift.reasoning.level.high",
        "xhigh" => "drift.reasoning.level.xhigh",
        "max" => "drift.reasoning.level.max",
        "ultra" => "drift.reasoning.level.ultra",
        "persistent" => "drift.reasoning.level.persistent",
        DEFAULT_LEVEL => "common.default",
        _ => return agent_label(name),
    };
    t(key).into()
}

/// The agents that can run a conversation, as the workspace defines them.
pub fn agent_items(agents: &[Agent]) -> Vec<Item> {
    let offered = |agent: &&Agent| matches!(agent.kind, AgentKind::Primary | AgentKind::All) && !agent.hidden;
    agents
        .iter()
        .filter(offered)
        .map(|agent| Item {
            id: agent.name.clone(),
            label: agent_label(&agent.name),
            hint: Some(agent.description.clone()).filter(|description| !description.is_empty()),
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use drift_types::session::Session;
    use serde_json::json;

    use super::{Choice, Pick, brief_model, days};
    use crate::prefs::Prefs;

    #[test]
    fn a_prompt_names_an_agent_only_when_another_was_picked() {
        let subagent: Session = serde_json::from_value(json!({
            "id": "s", "workspaceId": "w", "parentId": "p", "visibility": "hidden", "title": "Look around",
            "agent": "general", "createdAt": 0, "updatedAt": 0,
        }))
        .unwrap();
        let sent = |agent: Option<&str>| {
            let pick = Pick {
                agent: agent.map(String::from),
                ..Default::default()
            };
            Choice::resolve(Some(&pick), Some(&subagent), &Prefs::default(), &[]).sendable_agent(Some(&subagent))
        };

        assert_eq!(sent(None), None, "a subagent keeps its own");
        assert_eq!(sent(Some("general")), None);
        assert_eq!(sent(Some("plan")).as_deref(), Some("plan"));
    }

    #[test]
    fn a_brief_name_drops_the_maker_but_never_leaves_only_a_version() {
        for (name, brief) in [
            ("Claude Opus 5.6", "Opus 5.6"),
            ("Gemini 3 Pro", "Gemini 3 Pro"),
            ("GPT-5.5 Codex Max", "GPT-5.5 Codex Max"),
            ("Grok 5", "Grok 5"),
            ("Sonnet", "Sonnet"),
        ] {
            assert_eq!(brief_model(name), brief);
        }
    }

    #[test]
    fn dates_count_days_since_1970() {
        assert_eq!(days("1970-01-01"), Some(0));
        assert_eq!(days("2000-03-01"), Some(11_017));
        assert_eq!(days("2026-12-21"), Some(20_808));
        assert_eq!(days("soon"), None);
    }
}

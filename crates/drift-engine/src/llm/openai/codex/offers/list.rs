//! Fetching and reading the account's Codex model list.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{Budget, Offer, Shape};
use crate::llm::Credential;

/// The list is a few kilobytes; anything far larger is not it.
const MAX_BODY: usize = 2 * 1024 * 1024;

/// The Daybreak programs Drift knows, in the order it prefers them.
const PROGRAMS: [&str; 2] = ["daybreak_blue", "daybreak_red"];

#[derive(Deserialize)]
struct ModelList {
    models: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    slug: String,
    #[serde(default)]
    available_access_programs: Programs,
    #[serde(default)]
    service_tiers: Vec<Tier>,
    #[serde(default)]
    supports_search_tool: bool,
    #[serde(default)]
    visibility: Option<String>,
    context_window: Option<u64>,
    max_context_window: Option<u64>,
    effective_context_window_percent: Option<u64>,
    #[serde(default)]
    supported_reasoning_levels: Vec<Level>,
    multi_agent_reasoning_effort: Option<String>,
    #[serde(default)]
    supports_reasoning_effort_updates: bool,
    #[serde(default)]
    use_responses_lite: bool,
    tool_mode: Option<String>,
    #[serde(default)]
    model_messages: Messages,
}

#[derive(Deserialize)]
struct Level {
    effort: String,
}

#[derive(Default, Deserialize)]
struct Messages {
    persistent_instructions: Option<String>,
    persistent_turn_budget: Option<TurnBudget>,
}

#[derive(Deserialize)]
struct TurnBudget {
    instructions: String,
    deadline_template: String,
    budget_seconds: u64,
    refresh_interval_seconds: Option<u64>,
}

#[derive(Default, Deserialize)]
struct Programs {
    #[serde(default)]
    cyber: Vec<String>,
}

#[derive(Deserialize)]
struct Tier {
    id: String,
}

/// The account's offers by model slug; `None` when the list could not be fetched or read.
pub(super) async fn fetch(
    client: &reqwest::Client,
    base: &str,
    credential: &Credential,
) -> Option<BTreeMap<String, Offer>> {
    let Credential::OAuth { access, account, .. } = credential else {
        return None;
    };

    // The backend refuses the list without a client version.
    let request = client.get(format!("{base}/models?client_version={}", crate::VERSION));
    let request = crate::llm::openai::signed_by_subscription(request, access, account.as_deref());

    let response = request.send().await.ok()?.error_for_status().ok()?;
    let body = bounded(response).await?;
    let list: ModelList = serde_json::from_slice(&body).ok()?;

    Some(list.models.into_iter().map(offer).collect())
}

async fn bounded(mut response: reqwest::Response) -> Option<Vec<u8>> {
    let mut body = Vec::new();

    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > MAX_BODY {
            return None;
        }
        body.extend_from_slice(&chunk);
    }

    Some(body)
}

fn offer(entry: Entry) -> (String, Offer) {
    let offered = &entry.available_access_programs.cyber;
    let program = PROGRAMS
        .into_iter()
        .find(|program| offered.iter().any(|value| value == program))
        .map(String::from);
    let tiers = entry.service_tiers.iter().map(|tier| tier.id.clone()).collect();
    let shape = shape(&entry);

    let offer = Offer {
        program,
        tiers,
        tool_search: entry.supports_search_tool,
        shape,
    };

    (entry.slug, offer)
}

/// How Codex runs the model, when the entry says at least its window.
fn shape(entry: &Entry) -> Option<Shape> {
    let window = entry.max_context_window.or(entry.context_window)?;
    let levels: Vec<String> = entry
        .supported_reasoning_levels
        .iter()
        .map(|level| level.effort.clone())
        .collect();
    let budget = entry
        .model_messages
        .persistent_turn_budget
        .as_ref()
        .map(|budget| Budget {
            instructions: budget.instructions.clone(),
            deadline: budget.deadline_template.clone(),
            seconds: budget.budget_seconds,
            refresh_seconds: budget.refresh_interval_seconds.unwrap_or(budget.budget_seconds),
        });

    Some(Shape {
        hidden: entry.visibility.as_deref() == Some("hide"),
        window,
        usable_percent: entry.effective_context_window_percent.unwrap_or(100).clamp(1, 100),
        ultra_effort: ultra_effort(entry.multi_agent_reasoning_effort.as_deref(), &levels),
        levels,
        effort_updates: entry.supports_reasoning_effort_updates,
        lite: entry.use_responses_lite,
        code_mode: entry.tool_mode.as_deref() == Some("code_mode_only"),
        persistent: entry.model_messages.persistent_instructions.clone().zip(budget),
    })
}

/// What Ultra sends, as Codex resolves it: the model's multi-agent effort when it lists that level, else `max`, else
/// its strongest ordinary level.
fn ultra_effort(multi_agent: Option<&str>, levels: &[String]) -> String {
    let ordinary = |level: &&String| !matches!(level.as_str(), "ultra" | "persistent");
    let listed = |wanted: &str| levels.iter().filter(ordinary).any(|level| level == wanted);

    match multi_agent {
        Some(effort) if listed(effort) => effort.to_string(),
        _ if listed("max") => "max".into(),
        _ => levels
            .iter()
            .rev()
            .find(ordinary)
            .cloned()
            .unwrap_or_else(|| "medium".into()),
    }
}

#[cfg(test)]
pub(super) fn read(json: serde_json::Value) -> BTreeMap<String, Offer> {
    let list: ModelList = serde_json::from_value(json).unwrap();
    list.models.into_iter().map(offer).collect()
}

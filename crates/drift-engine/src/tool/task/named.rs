//! What a delegating call names: the worker, by any id a conversation has known it by, and the model.

use super::{Context, ToolError, required_str};
use crate::llm::antigravity::{PREFIX, conversation_id};
use crate::llm::catalog::Catalog;
use crate::session::tasks::{Mode, TaskRecord};
use crate::session::types::ModelRef;
use serde_json::Value;

/// How many models a refusal suggests.
const SUGGESTED: usize = 5;

/// The worker of `parent` that `id` names: by its task id, its conversation's id, or the id Antigravity's models know
/// that conversation by, which a conversation that changed models still calls it. One continued since is its latest run.
pub(crate) fn worker(ctx: &Context, parent: &str, id: &str) -> Result<Option<TaskRecord>, ToolError> {
    let tasks = ctx.engine.store.tasks_of(parent)?;
    let is_named = |task: &&TaskRecord| {
        task.id == id || task.session_id == id || conversation_id(&task.session_id).eq_ignore_ascii_case(id)
    };
    let Some(session) = tasks.iter().find(is_named).map(|task| task.session_id.clone()) else {
        return Ok(None);
    };

    Ok(tasks.into_iter().rev().find(|task| task.session_id == session))
}

/// The agent of the worker a call continues, else the one it asks for.
pub(super) fn agent(ctx: &Context, input: &Value) -> String {
    let resumed = input["task_id"]
        .as_str()
        .and_then(|id| worker(ctx, &ctx.session_id, id).ok().flatten())
        .map(|task| task.agent);

    resumed.unwrap_or_else(|| input["subagent_type"].as_str().unwrap_or("general").to_string())
}

/// A task this conversation launched, or a refusal naming why not.
pub(super) fn owned(ctx: &Context, input: &Value) -> Result<TaskRecord, ToolError> {
    owned_id(ctx, required_str(input, "task_id")?)
}

pub(super) fn owned_id(ctx: &Context, id: &str) -> Result<TaskRecord, ToolError> {
    if let Some(task) = worker(ctx, &ctx.session_id, id)? {
        return Ok(task);
    }

    Err(ToolError(match ctx.engine.store.task(id)? {
        Some(_) => format!("{id} was not launched from this conversation"),
        None => format!("no task {id}; task_output without an id lists the subagents this conversation launched"),
    }))
}

/// A background task of this conversation; a foreground result belongs to the call that launched it.
pub(super) fn owned_background(ctx: &Context, id: &str) -> Result<TaskRecord, ToolError> {
    let task = owned_id(ctx, id)?;
    if task.mode == Mode::Foreground {
        return Err(ToolError(format!(
            "{} ran in the foreground; its result is the result of the task call that launched it",
            task.id
        )));
    }

    Ok(task)
}

/// A worker the caller may write to: one it launched, or one launched beside it.
pub(crate) fn reachable(ctx: &Context, id: &str, own: Option<&TaskRecord>) -> Result<TaskRecord, ToolError> {
    if let Some(own) = own
        && let Some(beside) = worker(ctx, &own.parent_session_id, id)?
    {
        return Ok(beside);
    }

    owned_id(ctx, id)
}

/// The model this call names, which must be one the catalog has.
pub(super) fn model(ctx: &Context, input: &Value) -> Result<Option<ModelRef>, ToolError> {
    let Some(text) = input["model"].as_str().map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    let catalog = ctx.engine.catalog_view();
    if let Some(found) = find_model(&catalog, text) {
        return Ok(Some(found));
    }

    let close = closest(&catalog, text);
    let hint = match close.is_empty() {
        true => "`model` is `provider/model`, such as anthropic/claude-haiku-4-5".to_string(),
        false => format!("the closest are {}", close.join(", ")),
    };
    Err(ToolError(format!(
        "no model `{text}` among the connected providers; {hint}"
    )))
}

/// The model `text` names exactly, else the only one it can mean when written a little differently: `claude-opus-5.5`
/// for `claude-opus-5-5`, or a Gemini model without the prefix that marks it as a Google sign-in's.
fn find_model(catalog: &Catalog, text: &str) -> Option<ModelRef> {
    let (provider, id) = text.split_once('/').unwrap_or(("", text));
    let known = catalog.providers.get(provider);
    if known.is_some_and(|known| known.models.contains_key(id)) {
        return Some(reference(provider, id));
    }

    // A provider that is not connected, such as `antigravity`, says nothing about which one is meant.
    let asked = plain(if known.is_some() { id } else { text.rsplit('/').next()? });
    let mut found = catalog
        .providers
        .iter()
        .filter(|(name, _)| known.is_none() || *name == provider)
        .flat_map(|(name, listed)| listed.models.keys().map(move |id| (name, id)))
        .filter(|(_, id)| plain(id) == asked);
    let (name, id) = found.next()?;

    found.next().is_none().then(|| reference(name, id))
}

fn reference(provider: &str, model: &str) -> ModelRef {
    ModelRef {
        provider: provider.into(),
        model: model.into(),
    }
}

/// A model's id without case, the marks between its words or Antigravity's prefix.
fn plain(id: &str) -> String {
    let id = id.to_lowercase().replace(['.', ' ', '_'], "-");

    id.strip_prefix(PREFIX).unwrap_or(&id).to_string()
}

/// The models that share the most of `text`'s words, best first.
fn closest(catalog: &Catalog, text: &str) -> Vec<String> {
    let words = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .collect()
    };
    let asked = words(text);
    let mut scored: Vec<(usize, String)> = catalog
        .providers
        .iter()
        .flat_map(|(provider, listed)| listed.models.keys().map(move |id| format!("{provider}/{id}")))
        .map(|name| {
            let has = words(&name);
            (asked.iter().filter(|word| has.contains(word)).count(), name)
        })
        .filter(|(shared, _)| *shared > 1)
        .collect();
    scored.sort_by(|(left, one), (right, other)| {
        right
            .cmp(left)
            .then(one.len().cmp(&other.len()))
            .then_with(|| one.cmp(other))
    });

    scored.into_iter().take(SUGGESTED).map(|(_, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::{closest, find_model};
    use crate::llm::catalog::Catalog;

    fn catalog() -> Catalog {
        let mut catalog = Catalog::bundled();
        catalog
            .providers
            .retain(|name, _| ["anthropic", "google"].contains(&name.as_str()));
        let google = catalog.providers.get_mut("google").unwrap();
        let (_, neon) = google.models.pop_first().unwrap();
        google.models = [("antigravity-gemini-4-neon".to_string(), neon)].into();

        catalog
    }

    fn found(text: &str) -> Option<String> {
        find_model(&catalog(), text).map(|model| format!("{}/{}", model.provider, model.model))
    }

    #[test]
    fn a_model_written_a_little_differently_is_the_one_it_can_only_mean() {
        let sonnet = Some("anthropic/claude-sonnet-4-5".to_string());
        assert_eq!(found("anthropic/claude-sonnet-4-5"), sonnet);
        assert_eq!(found("anthropic/claude-sonnet-4.5"), sonnet);
        assert_eq!(found("claude-sonnet-4.5"), sonnet);

        let neon = Some("google/antigravity-gemini-4-neon".to_string());
        assert_eq!(found("google/gemini-4-neon"), neon);
        assert_eq!(found("antigravity/gemini-4-neon"), neon);
        assert_eq!(found("google/gemini-9"), None);
        assert_eq!(found("anthropic/gemini-4-neon"), None, "a connected provider is meant");
    }

    #[test]
    fn a_name_two_providers_have_is_not_guessed() {
        let mut catalog = catalog();
        let mut again = catalog.providers["anthropic"].clone();
        again.id = "other".into();
        catalog.providers.insert("other".into(), again);

        assert!(find_model(&catalog, "claude-sonnet-4.5").is_none());
        assert_eq!(
            closest(&catalog, "unknown/claude-sonnet-4.5")[..2],
            ["other/claude-sonnet-4-5", "anthropic/claude-sonnet-4-5"]
        );
    }
}

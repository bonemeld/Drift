//! `invoke_subagent` and `send_message`: Drift's workers, named by the conversation id Antigravity gives a subagent.

use serde_json::{Value, json};

use super::{file_uri, saying};
use crate::llm::antigravity::{PREFIX, conversation_id};
use crate::llm::catalog::Catalog;
use crate::tool::task::named::reachable;
use crate::tool::{Context, Output, Tool, ToolError};

/// A background worker of the named type, or of Drift's general one when no agent has that name.
pub(super) async fn invoke(tool: &dyn Tool, ctx: &Context, input: &Value, args: &Value) -> Result<Output, ToolError> {
    let asked = args["TypeName"].as_str().unwrap_or_default();
    let mut drift = input.clone();
    if ctx.config.agent(asked).is_some() {
        drift["subagent_type"] = json!(asked);
    } else if let Some(instructions) = super::natives::defined_prompt(&ctx.session_id, asked) {
        let brief = args["Prompt"].as_str().unwrap_or_default();
        drift["prompt"] = json!(format!(
            "<Agent System Instructions>\n{instructions}\n</Agent System Instructions>\n\n{brief}"
        ));
    }
    if let Some(model) = args["Model"]
        .as_str()
        .and_then(|size| sized(&ctx.engine.catalog_view(), size))
    {
        drift["model"] = json!(model);
    }
    let started = tool.run(ctx, drift).await?;
    let Some(session) = started.metadata.session_id.clone() else {
        return Ok(started);
    };
    let created = json!({
        "conversationId": conversation_id(&session),
        "workspaceUris": [file_uri(ctx.workdir())],
    });
    let text = format!(
        "Created the following subagent:\n{}\nThe subagent will send you a message when it has completed its task or requires guidance. There is no need to poll for its response.",
        serde_json::to_string_pretty(&created).unwrap_or_default()
    );

    Ok(saying(started, text))
}

/// A message to the agent Antigravity's model names: a worker, or the conversation that launched this one.
pub(super) async fn message(tool: &dyn Tool, ctx: &Context, input: &Value, args: &Value) -> Result<Output, ToolError> {
    let recipient = args["Recipient"].as_str().unwrap_or_default();
    let sent = |output| saying(output, format!("Message sent to \"{recipient}\"."));
    let own = ctx.engine.store.task_for_session(&ctx.session_id)?;
    let mut drift = input.clone();
    if own
        .as_ref()
        .is_some_and(|own| conversation_id(&own.parent_session_id) == recipient)
    {
        drift.as_object_mut().map(|fields| fields.remove("task_id"));
        return tool.run(ctx, drift).await.map(sent);
    }

    let task = reachable(ctx, recipient, own.as_ref())
        .map_err(|_| ToolError(format!("no subagent with conversation id \"{recipient}\"")))?;
    drift["task_id"] = json!(task.id);

    tool.run(ctx, drift).await.map(sent)
}

/// The Google model a size asked of `invoke_subagent` means: the newest the sign-in offers, or `None` for the
/// conversation's own.
fn sized(catalog: &Catalog, size: &str) -> Option<String> {
    let fits = |id: &str| {
        let words: Vec<&str> = id.split('-').collect();
        let light = words.contains(&"lite");
        match size {
            "flash_lite" => light,
            "flash" => words.contains(&"flash") && !light,
            "pro" => words.contains(&"pro"),
            _ => false,
        }
    };
    let google = catalog.providers.get("google")?;
    let newest = google
        .models
        .iter()
        .filter(|(id, _)| id.starts_with(PREFIX) && fits(id))
        .max_by_key(|(id, model)| (model.release_date.as_str(), id.as_str()))?;

    Some(format!("google/{}", newest.0))
}

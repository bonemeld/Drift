//! `invoke_subagent` and `send_message`: Drift's workers, named by the conversation id Antigravity gives a subagent.

use serde_json::{Value, json};

use super::{file_uri, saying};
use crate::llm::antigravity::conversation_id;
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

/// A message to the worker whose conversation id Antigravity's model names.
pub(super) async fn message(tool: &dyn Tool, ctx: &Context, input: &Value, args: &Value) -> Result<Output, ToolError> {
    let recipient = args["Recipient"].as_str().unwrap_or_default();
    let tasks = ctx.engine.store.tasks_of(&ctx.session_id).unwrap_or_default();
    let task = tasks
        .iter()
        .find(|task| conversation_id(&task.session_id) == recipient)
        .ok_or_else(|| ToolError(format!("no subagent with conversation id \"{recipient}\"")))?;
    let mut drift = input.clone();
    drift["task_id"] = json!(task.id);
    let sent = tool.run(ctx, drift).await?;

    Ok(saying(sent, format!("Message sent to \"{recipient}\".")))
}

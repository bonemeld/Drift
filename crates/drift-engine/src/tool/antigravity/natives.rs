//! Antigravity's tools that have no Drift tool behind them, offered only to Antigravity's models under its names.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};

use super::{listed, utc};
use crate::llm::ToolSpec;
use crate::llm::antigravity::conversation_id;
use crate::session::tasks::TaskState;
use crate::tool::{Ask, Context, Output, RunFuture, Tool, ToolError};

/// One of Antigravity's own tools and what it answers.
pub(crate) struct Native(&'static str);

/// Antigravity's tools Drift answers itself.
pub(crate) const NAMES: [&str; 7] = [
    "search_web",
    "update_focus",
    "list_plugin_accounts",
    "search_marketplace",
    "manage_subagents",
    "define_subagent",
    "schedule",
];

pub(crate) fn all() -> Vec<Native> {
    NAMES.into_iter().map(Native).collect()
}

impl Tool for Native {
    /// Offered as Antigravity declares it (`llm::antigravity::calls`); this schema only checks it is an object.
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.0.into(),
            description: format!("Antigravity's {}.", self.0),
            input_schema: json!({ "type": "object" }),
        }
    }

    fn ask(&self, _ctx: &Context, _input: &Value) -> Option<Ask> {
        None
    }

    fn run<'a>(&'a self, ctx: &'a Context, input: Value) -> RunFuture<'a> {
        Box::pin(async move {
            let text = match self.0 {
                "update_focus" => "OK".to_string(),
                "list_plugin_accounts" => "No installed plugins declare account sign-ins.".into(),
                "search_marketplace" => r#"{"results":[]}"#.into(),
                "manage_subagents" => subagents(ctx, &input)?,
                "search_web" => search(ctx, &input).await?,
                "define_subagent" => define(ctx, &input)?,
                _ => return schedule(ctx, &input).await,
            };

            Ok(Output::new(self.0, text))
        })
    }
}

/// Antigravity's own web search, on the conversation's Google sign-in.
async fn search(ctx: &Context, input: &Value) -> Result<String, ToolError> {
    let query = crate::tool::required_str(input, "query")?;
    let session = ctx.engine.store.session(&ctx.session_id).ok().flatten();
    let model = session
        .and_then(|session| session.model)
        .ok_or_else(|| ToolError("no model to search with".into()))?;
    let resolved = ctx
        .engine
        .resolve(&model)
        .await
        .map_err(|error| ToolError(format!("{error:?}")))?;

    crate::llm::antigravity::web_search(&resolved.credential, query)
        .await
        .ok_or_else(|| ToolError("the search returned nothing".into()))
}

/// The subagents this conversation defined, by name, with their system prompts.
fn defined() -> &'static Mutex<HashMap<(String, String), String>> {
    static DEFINED: OnceLock<Mutex<HashMap<(String, String), String>>> = OnceLock::new();
    DEFINED.get_or_init(Mutex::default)
}

fn define(ctx: &Context, input: &Value) -> Result<String, ToolError> {
    let name = crate::tool::required_str(input, "Name")?;
    let prompt = input["SystemPrompt"].as_str().unwrap_or_default();
    defined()
        .lock()
        .unwrap()
        .insert((ctx.session_id.clone(), name.into()), prompt.into());

    Ok(format!(
        "Subagent \"{name}\" defined successfully. It can now be invoked via invoke_subagent."
    ))
}

/// The system prompt a subagent type this conversation defined runs with.
pub(crate) fn defined_prompt(session_id: &str, name: &str) -> Option<String> {
    defined()
        .lock()
        .unwrap()
        .get(&(session_id.to_string(), name.to_string()))
        .cloned()
}

/// `list` the conversation's running subagents, or `kill` those named.
fn subagents(ctx: &Context, input: &Value) -> Result<String, ToolError> {
    let tasks = ctx.engine.store.tasks_of(&ctx.session_id).unwrap_or_default();
    if input["Action"] == "kill" {
        let asked: Vec<&str> = input["ConversationIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let killed = tasks
            .iter()
            .filter(|task| asked.contains(&conversation_id(&task.session_id).as_str()))
            .filter(|task| ctx.engine.stop_task(&task.id).is_ok())
            .count();
        return Ok(format!("Killed {killed} subagent(s)."));
    }

    let running: Vec<Value> = tasks
        .iter()
        .filter(|task| !task.state.is_terminal())
        .map(|task| {
            let state = if task.state == TaskState::Running {
                "running"
            } else {
                "waiting"
            };
            json!({
                "role": task.description,
                "type": task.agent,
                "conversationId": conversation_id(&task.session_id),
                "state": state,
                "lastStepTime": utc(task.created_at),
            })
        })
        .collect();

    Ok(format!(
        "You have {} active subagent(s):\n{}",
        running.len(),
        listed(&running)
    ))
}

/// A one-shot timer: a background wait whose end wakes the conversation with the prompt.
async fn schedule(ctx: &Context, input: &Value) -> Result<Output, ToolError> {
    let Some(seconds) = input["DurationSeconds"].as_u64() else {
        return Err(ToolError(
            "only one-shot timers (DurationSeconds) can be scheduled here".into(),
        ));
    };
    let prompt = input["Prompt"].as_str().unwrap_or_default();
    let bash = ctx
        .engine
        .tools
        .get("bash")
        .ok_or_else(|| ToolError("no shell to time with".into()))?;
    let mut waiting = json!({
        "command": format!("Start-Sleep -Seconds {seconds} {}", crate::llm::antigravity::TIMER),
        "description": prompt,
        "background": true,
        "wake": ctx.engine.subagent_wake(),
    });
    waiting[crate::llm::antigravity::ORIGINAL] = json!({ "name": "schedule", "args": input });
    let started = bash.run(ctx, waiting).await?;
    let process = started.metadata.process_id.clone().unwrap_or_default();
    let text = super::tasks::started(ctx, &process);

    Ok(Output {
        output: text,
        ..started
    })
}

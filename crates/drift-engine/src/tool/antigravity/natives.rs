//! Antigravity's tools that have no Drift tool behind them, offered only to Antigravity's models under its names.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};

use super::{listed, utc};
use crate::llm::ToolSpec;
use crate::llm::antigravity::conversation_id;
use crate::session::tasks::{TaskRecord, TaskState};
use crate::tool::task::named::worker;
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

/// `list` the conversation's running subagents, `kill` those named or `kill_all`.
fn subagents(ctx: &Context, input: &Value) -> Result<String, ToolError> {
    let mut tasks = ctx.engine.store.tasks_of(&ctx.session_id)?;
    if let Some(action @ ("kill" | "kill_all")) = input["Action"].as_str() {
        if action == "kill" {
            tasks = named(ctx, &input["ConversationIds"])?;
        }
        let killed = tasks
            .iter()
            .filter(|task| !task.state.is_terminal() && ctx.engine.stop_task(&task.id).is_ok())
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

/// The subagents of this conversation that `ids` name; one it does not know is refused before any is stopped.
fn named(ctx: &Context, ids: &Value) -> Result<Vec<TaskRecord>, ToolError> {
    ids.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|id| {
            worker(ctx, &ctx.session_id, id)?
                .ok_or_else(|| ToolError(format!("no subagent with conversation id \"{id}\"")))
        })
        .collect()
}

/// A one-shot timer: a background wait whose end wakes the conversation with the prompt; with a `TimerCondition` it
/// ends unsaid once the conversation hears from that sender first.
async fn schedule(ctx: &Context, input: &Value) -> Result<Output, ToolError> {
    let Some(seconds) = input["DurationSeconds"].as_u64() else {
        return Err(ToolError(
            "recurring schedules (CronExpression) do not run here: set a one-shot timer with DurationSeconds, and set the next when it notifies you".into(),
        ));
    };
    let until = condition(ctx, input["TimerCondition"].as_str().unwrap_or("never"))?;
    let prompt = input["Prompt"].as_str().unwrap_or_default();
    let original = json!({ "name": "schedule", "args": input });
    let wait = format!("{seconds} {}", crate::llm::antigravity::TIMER);
    let started = timer(ctx, &wait, prompt, original, until).await?;
    let process = started.metadata.process_id.clone().unwrap_or_default();
    let text = super::tasks::started(ctx, &process);

    Ok(Output {
        output: text,
        ..started
    })
}

/// The sender a `TimerCondition` waits for: a running task (Drift's process), a subagent (its worker's session), `any`,
/// or none for `never`.
fn condition(ctx: &Context, asked: &str) -> Result<Option<String>, ToolError> {
    if asked == "never" || asked.is_empty() {
        return Ok(None);
    }
    if asked == "any" {
        return Ok(Some(asked.into()));
    }
    let task = ctx
        .engine
        .processes
        .get(asked)
        .filter(|handle| handle.session_id == ctx.session_id && handle.exit().is_none())
        .map(|handle| handle.id.clone());
    let subagent = || {
        let task = worker(ctx, &ctx.session_id, asked).ok().flatten()?;
        (!task.state.is_terminal()).then_some(task.session_id)
    };

    task.or_else(subagent).map(Some).ok_or_else(|| {
        ToolError(format!(
            "invalid TimerCondition {asked:?}: must be \"never\", \"any\", or the sender ID of a running background task or a subagent of this conversation"
        ))
    })
}

/// Starts `Start-Sleep {wait}` in the background, `wait` being its seconds and marker, whose end tells `description`; a
/// subagent sleeps on it. With `until` it ends unsaid once the conversation hears from that sender.
pub(super) async fn timer(
    ctx: &Context,
    wait: &str,
    description: &str,
    original: Value,
    until: Option<String>,
) -> Result<Output, ToolError> {
    let bash = ctx
        .engine
        .tools
        .get("bash")
        .ok_or_else(|| ToolError("no shell to time with".into()))?;
    let mut waiting = json!({
        "command": format!("Start-Sleep -Seconds {wait}"),
        "description": description,
        "background": true,
        "wake": ctx.engine.subagent_wake(),
    });
    waiting[crate::llm::antigravity::ORIGINAL] = original;
    let started = bash.run(ctx, waiting).await?;
    let handle = started
        .metadata
        .process_id
        .as_deref()
        .and_then(|process| ctx.engine.processes.get(process));
    if let (Some(handle), Some(sender)) = (handle, until) {
        handle.end_on_news_from(&sender);
        // The sender may have ended while the timer started.
        let gone = ctx
            .engine
            .processes
            .get(&sender)
            .is_some_and(|watched| watched.exit().is_some());
        if gone {
            handle.heard_from(&sender);
        }
    }

    Ok(started)
}

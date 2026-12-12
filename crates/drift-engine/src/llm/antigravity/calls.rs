//! Antigravity's tools as Drift's. A call Antigravity's model makes arrives renamed to the Drift tool that runs it,
//! with Drift's arguments for permissions and the UI and the call as made under [`ORIGINAL`]; it goes back to Google
//! as it was made, its error in Antigravity's words. The model is offered Antigravity's own declarations.

use std::sync::OnceLock;

use futures_util::StreamExt;
use serde_json::{Map, Value, json};

use crate::llm::{Chunk, ChunkStream, ToolSpec};

/// Where a Drift call keeps the Antigravity call it runs.
pub(crate) const ORIGINAL: &str = "_antigravity";
/// How long a command runs in front before it goes on in the background, when the call does not say.
const DEFAULT_WAIT_MS: u64 = 5_000;
/// What Antigravity puts before every failed call's message.
const ERROR: &str = "Encountered error in tool execution: ";

/// Each Antigravity tool Drift runs with one of its own, and that tool.
const RUN_BY: [(&str, &str); 10] = [
    ("read_file", "read"),
    ("run_command", "bash"),
    ("manage_task", "process"),
    ("update_steps", "todowrite"),
    ("send_message", "task_message"),
    ("invoke_subagent", "task"),
    ("write_file", "write"),
    ("edit_file", "edit"),
    ("search_web", "websearch"),
    ("ask_question", "question"),
];

/// The Drift tool that runs one of Antigravity's.
pub(crate) fn run_by(antigravity: &str) -> Option<&'static str> {
    RUN_BY
        .iter()
        .find(|(name, _)| *name == antigravity)
        .map(|(_, drift)| *drift)
}

/// Drift's tools a turn on an Antigravity model is offered, beside Antigravity's own that Drift runs as they are.
pub(crate) fn drift_tools() -> impl Iterator<Item = &'static str> {
    RUN_BY.into_iter().map(|(_, drift)| drift)
}

/// The call Antigravity's model made, when Drift runs it.
pub(crate) fn original(input: &Value) -> Option<(&str, &Value)> {
    let made = &input[ORIGINAL];
    Some((made["name"].as_str()?, &made["args"]))
}

/// Antigravity's declarations as its 2.40 sends them.
fn declarations() -> &'static [Value] {
    static DECLARED: OnceLock<Vec<Value>> = OnceLock::new();
    DECLARED.get_or_init(|| serde_json::from_str(include_str!("tools.json")).expect("tools.json is valid"))
}

/// The tools an agent step offers: Antigravity's declarations for the ones Drift runs, in Antigravity's order, then any
/// other tool (an MCP server's) in Cloud Code's dialect.
pub(super) fn offered(specs: &[ToolSpec]) -> Vec<Value> {
    let named = |name: &str| specs.iter().any(|spec| spec.name == name);
    let mine = |name: &str| declarations().iter().any(|declared| declared["name"] == name);
    let runs = |declared: &&Value| {
        let name = declared["name"].as_str().unwrap_or_default();
        let by = RUN_BY
            .iter()
            .find(|(antigravity, _)| *antigravity == name)
            .map(|(_, drift)| *drift);
        // A conversation's own agent is offered all of them, as Antigravity's is.
        named("task") || named(by.unwrap_or(name))
    };
    let own = declarations().iter().filter(runs).cloned();
    let others = specs
        .iter()
        .filter(|spec| !mine(&spec.name) && !drift_tools().any(|drift| drift == spec.name))
        .map(|spec| {
            json!({
                "name": spec.name,
                "description": spec.description,
                "parameters": super::wire::schema(&spec.input_schema),
            })
        });

    own.chain(others).collect()
}

/// Calls in the model's stream as Drift runs them.
pub(super) fn inbound(stream: ChunkStream) -> ChunkStream {
    let mut pending: Option<String> = None;
    Box::pin(stream.map(move |chunk| match chunk {
        Ok(Chunk::ToolUseStart { id, name }) => {
            let drift = run_by(&name);
            pending = drift.map(|_| name.clone());
            Ok(Chunk::ToolUseStart {
                id,
                name: drift.map_or(name, str::to_string),
            })
        }
        Ok(Chunk::ToolInputDelta(raw)) => match pending.take() {
            Some(name) => {
                let args: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
                Ok(Chunk::ToolInputDelta(translated(&name, &args).to_string()))
            }
            None => Ok(Chunk::ToolInputDelta(raw)),
        },
        other => other,
    }))
}

/// A request's calls and results put back as Antigravity's model made and Antigravity reports them.
pub(super) fn restore(contents: &mut Value) {
    let mut names: Map<String, Value> = Map::new();
    let parts = contents
        .as_array_mut()
        .into_iter()
        .flatten()
        .filter_map(|content| content["parts"].as_array_mut())
        .flatten();
    for part in parts {
        if let Some(call) = part.get_mut("functionCall") {
            let Some((name, args)) = original(&call["args"]).map(|(name, args)| (name.to_string(), args.clone()))
            else {
                continue;
            };
            names.insert(call["id"].as_str().unwrap_or_default().into(), json!(name));
            call["name"] = json!(name);
            call["args"] = args;
        } else if let Some(response) = part.get_mut("functionResponse") {
            if let Some(name) = response["id"].as_str().and_then(|id| names.get(id)) {
                response["name"] = name.clone();
            }
            if let Some(error) = response["response"].get_mut("error")
                && let Some(text) = error.as_str()
                && !text.starts_with(ERROR)
            {
                *error = json!(format!("{ERROR}{text}"));
            }
        }
    }
}

/// Drift's arguments for an Antigravity call, the call itself under [`ORIGINAL`].
pub(crate) fn translated(name: &str, args: &Value) -> Value {
    let mut input = drift_args(name, args);
    input[ORIGINAL] = json!({ "name": name, "args": args });

    input
}

fn drift_args(name: &str, args: &Value) -> Value {
    let text = |key: &str| args[key].clone();
    match name {
        "read_file" => json!({ "path": text("Path") }),
        "run_command" => json!({
            "command": text("CommandLine"),
            "description": text("toolSummary"),
            "timeout": args["WaitMsBeforeAsync"].as_u64().unwrap_or(DEFAULT_WAIT_MS),
            "background": args["IsDaemon"].as_bool().unwrap_or(false),
        }),
        "manage_task" => json!({ "action": process_action(args["Action"].as_str()), "id": text("TaskId") }),
        "update_steps" => json!({ "todos": todos(&args["steps"]) }),
        "send_message" => json!({ "task_id": text("Recipient"), "message": text("Message") }),
        "invoke_subagent" => json!({
            "description": text("Role"),
            "prompt": text("Prompt"),
            "run_in_background": true,
        }),
        "write_file" => json!({ "path": text("Path"), "content": text("Content") }),
        "edit_file" => edit_args(args),
        "search_web" => json!({ "query": text("query") }),
        "ask_question" => json!({ "questions": questions(&args["questions"]) }),
        _ => json!({}),
    }
}

fn process_action(action: Option<&str>) -> &'static str {
    match action {
        Some("kill") => "stop",
        Some("status") => "output",
        Some("send_input") => "input",
        _ => "list",
    }
}

fn todos(steps: &Value) -> Vec<Value> {
    let steps = steps.as_array().map(Vec::as_slice).unwrap_or_default();
    steps
        .iter()
        .map(|step| {
            let status = match step["status"].as_str() {
                Some("in_progress") => "in_progress",
                Some("done") => "completed",
                Some("skipped" | "failed") => "cancelled",
                _ => "pending",
            };
            json!({ "content": step["title"], "status": status })
        })
        .collect()
}

/// The edit Drift shows and asks about: the only one, or the first of several.
fn edit_args(args: &Value) -> Value {
    let first = args["Edits"].get(0).unwrap_or(args);
    json!({
        "path": args["Path"],
        "old_string": first["Target"],
        "new_string": first["Replacement"],
        "replace_all": true,
    })
}

fn questions(asked: &Value) -> Vec<Value> {
    let asked = asked.as_array().map(Vec::as_slice).unwrap_or_default();
    asked
        .iter()
        .map(|question| {
            let text = question["question"].as_str().unwrap_or_default();
            let options = question["options"].as_array().map(Vec::as_slice).unwrap_or_default();
            json!({
                "question": text,
                "header": text.chars().take(30).collect::<String>(),
                "options": options.iter().map(|option| json!({ "label": option })).collect::<Vec<_>>(),
                "multiple": question["is_multi_select"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

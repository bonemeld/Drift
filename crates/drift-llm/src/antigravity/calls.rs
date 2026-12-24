//! Antigravity's tools as Drift's. A call Antigravity's model makes arrives renamed to the Drift tool that runs it,
//! with Drift's arguments for permissions and the UI and the call as made under [`ORIGINAL`]; it goes back to Google
//! as it was made, its error in Antigravity's words. The model is offered Antigravity's own declarations.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use futures_util::StreamExt;
use serde_json::{Map, Value, json};

use crate::{Chunk, ChunkStream, ToolSpec};

/// Where a Drift call keeps the Antigravity call it runs.
pub const ORIGINAL: &str = "_antigravity";
/// How long a command runs in front before it goes on in the background, when the call does not say.
const DEFAULT_WAIT_MS: u64 = 5_000;
/// What Antigravity puts before every failed call's message.
const ERROR: &str = "Encountered error in tool execution: ";

/// Each Antigravity tool Drift runs with one of its own, and that tool.
const RUN_BY: [(&str, &str); 9] = [
    ("read_file", "read"),
    ("run_command", "bash"),
    ("manage_task", "process"),
    ("update_steps", "todowrite"),
    ("send_message", "task_message"),
    ("invoke_subagent", "task"),
    ("write_file", "write"),
    ("edit_file", "edit"),
    ("ask_question", "question"),
];

/// The Drift tool that runs one of Antigravity's.
pub fn run_by(antigravity: &str) -> Option<&'static str> {
    RUN_BY
        .iter()
        .find(|(name, _)| *name == antigravity)
        .map(|(_, drift)| *drift)
}

/// Drift's tools a turn on an Antigravity model is offered, beside Antigravity's own that Drift runs as they are.
pub fn drift_tools() -> impl Iterator<Item = &'static str> {
    RUN_BY.into_iter().map(|(_, drift)| drift)
}

/// The call Antigravity's model made, when Drift runs it.
pub fn original(input: &Value) -> Option<(&str, &Value)> {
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
pub(super) fn inbound(stream: ChunkStream, tasks: Vec<(String, String)>) -> ChunkStream {
    let mut pending: Option<String> = None;
    Box::pin(stream.map(move |chunk| match chunk {
        Ok(Chunk::ToolUseStart { id, name }) => {
            let drift = run_by(&name);
            // A timer may name a task to wait for, which is Drift's process too.
            pending = (drift.is_some() || name == "schedule").then(|| name.clone());
            Ok(Chunk::ToolUseStart {
                id,
                name: drift.map_or(name, str::to_string),
            })
        }
        Ok(Chunk::ToolInputDelta(raw)) => match pending.take() {
            Some(name) => {
                let args: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
                let mut input = match run_by(&name) {
                    Some(_) => translated(&name, &args),
                    None => args,
                };
                // A task the model names by Antigravity's id is Drift's process.
                for key in ["id", "TimerCondition"] {
                    if let Some((_, process)) = tasks.iter().find(|(task, _)| input[key] == task.as_str()) {
                        input[key] = json!(process);
                    }
                }
                Ok(Chunk::ToolInputDelta(input.to_string()))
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
            let made = original(&call["args"]).map(|(name, args)| (name.to_string(), args.clone()));
            let drifts = || as_antigravity(call["name"].as_str().unwrap_or_default(), &call["args"]);
            let Some((name, args)) = made.or_else(drifts) else {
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
pub fn translated(name: &str, args: &Value) -> Value {
    let mut input = drift_args(name, args);
    input[ORIGINAL] = json!({ "name": name, "args": args });

    input
}

/// A call Antigravity's model made as Drift's own for another model that takes the conversation on: without the call
/// as it was made, and with all it asked for that Drift's arguments for permissions and the UI leave out.
pub fn as_drift(input: &mut Value) {
    let Some(fields) = input.as_object_mut() else { return };
    let Some(made) = fields.remove(ORIGINAL) else { return };
    let args = &made["args"];
    match made["name"].as_str() {
        Some("edit_file") => {
            let edits = args["Edits"].as_array().map(Vec::as_slice).unwrap_or_default();
            if edits.len() < 2 {
                return;
            }
            let each = |edit: &Value| json!({ "old_string": edit["Target"], "new_string": edit["Replacement"] });
            fields.retain(|key, _| key == "path");
            fields.insert("edits".into(), edits.iter().map(each).collect());
        }
        Some("read_file") => {
            let first = args["StartLine"].as_u64();
            if let Some(first) = first {
                fields.insert("offset".into(), json!(first));
            }
            if let Some(last) = args["EndLine"].as_u64() {
                fields.insert("limit".into(), json!((last + 1).saturating_sub(first.unwrap_or(1))));
            }
        }
        _ => {}
    }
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

/// The hex digits of a Drift id after its prefix.
const ID_DIGITS: usize = 24;

/// Drift's process ids in `text`, in order.
fn process_ids(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("proc_") {
        let digits = &rest[at + 5..];
        let length = digits.bytes().take_while(u8::is_ascii_hexdigit).count();
        if length == ID_DIGITS {
            found.push(format!("proc_{}", &digits[..ID_DIGITS]));
        }
        rest = &rest[at + 5..];
    }

    found
}

/// Antigravity's task ids and the Drift processes they name.
type Named = Vec<(String, String)>;

/// The names given so far, by conversation.
fn names() -> std::sync::MutexGuard<'static, HashMap<String, Named>> {
    static NAMED: OnceLock<Mutex<HashMap<String, Named>>> = OnceLock::new();
    NAMED
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The Drift process an Antigravity task id was given to, for another model that goes on with the conversation.
pub fn process_named(task: &str) -> Option<String> {
    let (conversation, _) = task.split_once("/task-")?;
    let names = names();
    let (_, process) = names.get(conversation)?.iter().find(|(known, _)| known == task)?;

    Some(process.clone())
}

/// Each background command a call started, named as Antigravity names its tasks: `{conversation}/task-{step}`, the
/// step of the call that started it. Drift's process ids in the request are replaced by those names; the pairs are
/// returned so the model's own references find their way back. Steps count from `first_step`, the steps before
/// the latest compaction, and names given before it are kept, as the model's summary still uses them.
pub(super) fn task_ids(contents: &mut Value, conversation: &str, first_step: usize) -> Vec<(String, String)> {
    let mut known = names();
    let named = known.entry(conversation.to_string()).or_default();
    let mut steps: HashMap<String, usize> = HashMap::new();
    let mut step = first_step;
    for content in contents.as_array().into_iter().flatten() {
        let parts = content["parts"].as_array().map(Vec::as_slice).unwrap_or_default();
        let results = parts.iter().any(|part| part.get("functionResponse").is_some());
        if results {
            for part in parts {
                let call = &part["functionResponse"]["id"];
                let output = part["functionResponse"]["response"].to_string();
                let Some(&at) = call.as_str().and_then(|call| steps.get(call)) else {
                    continue;
                };
                if let Some(process) = process_ids(&output).into_iter().next()
                    && !named.iter().any(|(_, known)| *known == process)
                {
                    named.push((format!("{conversation}/task-{at}"), process));
                }
            }
            continue;
        }
        step += 1;
        for part in parts {
            if let Some(id) = part["functionCall"]["id"].as_str() {
                step += 1;
                // Steps count from 0, the first prompt's.
                steps.insert(id.into(), step - 1);
            }
        }
    }
    rename(contents, named);

    named.clone()
}

/// Every string in `value` with Drift's process ids replaced by Antigravity's task ids.
fn rename(value: &mut Value, named: &[(String, String)]) {
    match value {
        Value::String(text) if text.contains("proc_") => {
            for (task, process) in named {
                *text = outside_paths(text, process, task);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| rename(item, named)),
        Value::Object(fields) => fields
            .iter_mut()
            .filter(|(key, _)| key.as_str() != "thoughtSignature")
            .for_each(|(_, item)| rename(item, named)),
        _ => {}
    }
}

#[cfg(test)]
pub(super) fn rename_for_tests(value: &mut Value, named: &[(String, String)]) {
    rename(value, named);
}

/// `text` with `process` replaced by `task`, except where it names a file (its log), which must stay readable.
fn outside_paths(text: &str, process: &str, task: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(process) {
        let in_path = rest[..at].ends_with(['/', '\\']);
        out.push_str(&rest[..at]);
        out.push_str(if in_path { process } else { task });
        rest = &rest[at + process.len()..];
    }
    out.push_str(rest);

    out
}

/// System messages that came right after a turn's tool results, put at the end of the last result as Antigravity
/// puts them; ones that came on their own stay a turn of their own.
pub(super) fn fold_notices(contents: &mut Value) {
    let Some(turns) = contents.as_array_mut() else {
        return;
    };
    let mut index = 1;
    while index < turns.len() {
        let notices: Option<Vec<String>> = turns[index]["parts"].as_array().and_then(|parts| {
            parts
                .iter()
                .map(|part| {
                    part["text"]
                        .as_str()
                        .filter(|text| text.starts_with(super::notices::PREAMBLE))
                })
                .map(|text| text.map(str::to_string))
                .collect()
        });
        let result = turns[index - 1]["parts"]
            .as_array_mut()
            .and_then(|parts| parts.iter_mut().rev().find_map(|part| part.get_mut("functionResponse")));
        let (Some(notices), Some(result)) = (notices.filter(|notices| !notices.is_empty()), result) else {
            index += 1;
            continue;
        };
        let response = &mut result["response"];
        let key = if response.get("error").is_some() {
            "error"
        } else {
            "output"
        };
        let said = response[key].as_str().unwrap_or_default();
        response[key] = json!(format!("{said}\n\n{}", notices.join("\n\n")));
        turns.remove(index);
    }
}

/// A call another model made with one of Drift's tools, as the Antigravity call that does the same; `None` for a
/// tool Antigravity has nothing like (an MCP server's keeps its own name).
fn as_antigravity(name: &str, input: &Value) -> Option<(String, Value)> {
    let text = |key: &str| input[key].as_str().unwrap_or_default().to_string();
    let quoted = |key: &str| format!("'{}'", text(key).replace('\'', "''"));
    let (name, args) = match name {
        "bash" => (
            "run_command",
            json!({ "CommandLine": text("command"), "WaitMsBeforeAsync": DEFAULT_WAIT_MS, "toolSummary": text("description") }),
        ),
        "read" => {
            let mut args = json!({ "Path": text("path") });
            let first = input["offset"].as_u64();
            if let Some(first) = first {
                args["StartLine"] = json!(first);
            }
            if let Some(limit) = input["limit"].as_u64() {
                args["EndLine"] = json!(first.unwrap_or(1) + limit.saturating_sub(1));
            }
            ("read_file", args)
        }
        "write" => (
            "write_file",
            json!({ "Path": text("path"), "Content": text("content"), "Overwrite": true }),
        ),
        "edit" => ("edit_file", drift_edit(input)),
        "websearch" => ("search_web", json!({ "query": text("query") })),
        "todowrite" => ("update_steps", json!({ "steps": steps(&input["todos"]) })),
        "question" => ("ask_question", json!({ "questions": asked(&input["questions"]) })),
        // One continued is messaged, as Antigravity continues a subagent.
        "task" if input["task_id"].is_string() => (
            "send_message",
            json!({ "Recipient": text("task_id"), "Message": text("prompt") }),
        ),
        "task" => {
            let kind = input["subagent_type"].as_str().unwrap_or("self");
            (
                "invoke_subagent",
                json!({ "TypeName": kind, "Role": text("description"), "Prompt": text("prompt") }),
            )
        }
        "task_message" => (
            "send_message",
            json!({ "Recipient": text("task_id"), "Message": text("message") }),
        ),
        "task_stop" => (
            "manage_subagents",
            match input["task_id"].as_str() {
                Some(id) => json!({ "Action": "kill", "ConversationIds": [id] }),
                None => json!({ "Action": "kill_all" }),
            },
        ),
        "process" => ("manage_task", managed(input)),
        "grep" => {
            let mut line = format!("rg -n {}", quoted("pattern"));
            if input["include"].is_string() {
                line = format!("{line} --glob {}", quoted("include"));
            }
            if input["path"].is_string() {
                line = format!("{line} {}", quoted("path"));
            }
            (
                "run_command",
                json!({ "CommandLine": line, "WaitMsBeforeAsync": DEFAULT_WAIT_MS, "toolSummary": "Search files" }),
            )
        }
        "glob" => {
            let mut line = format!("rg --files --glob {}", quoted("pattern"));
            if input["path"].is_string() {
                line = format!("{line} {}", quoted("path"));
            }
            (
                "run_command",
                json!({ "CommandLine": line, "WaitMsBeforeAsync": DEFAULT_WAIT_MS, "toolSummary": "Find files" }),
            )
        }
        _ => return None,
    };

    Some((name.to_string(), args))
}

fn drift_edit(input: &Value) -> Value {
    let pair = |edit: &Value| json!({ "Target": edit["old_string"], "Replacement": edit["new_string"] });
    match input["edits"].as_array().filter(|edits| !edits.is_empty()) {
        Some(edits) => json!({ "Path": input["path"], "Edits": edits.iter().map(pair).collect::<Vec<_>>() }),
        None => json!({ "Path": input["path"], "Target": input["old_string"], "Replacement": input["new_string"] }),
    }
}

fn steps(todos: &Value) -> Vec<Value> {
    let todos = todos.as_array().map(Vec::as_slice).unwrap_or_default();
    todos
        .iter()
        .map(|todo| {
            let status = match todo["status"].as_str() {
                Some("completed") => "done",
                Some("cancelled") => "skipped",
                Some("in_progress") => "in_progress",
                _ => "pending",
            };
            json!({ "title": todo["content"], "status": status })
        })
        .collect()
}

fn asked(questions: &Value) -> Vec<Value> {
    let questions = questions.as_array().map(Vec::as_slice).unwrap_or_default();
    questions
        .iter()
        .map(|question| {
            let options = question["options"].as_array().map(Vec::as_slice).unwrap_or_default();
            let labels: Vec<&Value> = options.iter().map(|option| &option["label"]).collect();
            let mut asked = json!({ "question": question["question"], "options": labels });
            if question["multiple"] == true {
                asked["is_multi_select"] = json!(true);
            }
            asked
        })
        .collect()
}

fn managed(input: &Value) -> Value {
    let action = match input["action"].as_str() {
        Some("stop") => "kill",
        Some("output" | "wait") => "status",
        Some("input") => "send_input",
        _ => "list",
    };
    let mut args = json!({ "Action": action });
    if let Some(id) = input["id"].as_str() {
        args["TaskId"] = json!(id);
    }
    if let Some(text) = input["text"].as_str() {
        args["Input"] = json!(text);
    }
    args
}

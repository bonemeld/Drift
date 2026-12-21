//! Code mode: a model whose Codex list says `code_mode_only` reaches its tools from JavaScript it writes in one
//! `exec` call, as Codex runs it; `wait` resumes a script that yielded. Why and how: docs/engine-rewrite.md, "Code mode".

mod cell;
mod declarations;
mod output;

pub use cell::Reach;
pub(crate) use cell::{Cell, Ending, Event};
pub(crate) use output::{DEFAULT_MAX_TOKENS, Status, result};

use crate::llm::{FREEFORM, ToolSpec};
use crate::tool::{Ask, Context, Output, RunFuture, Tool, ToolError};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

pub const EXEC: &str = "exec";
pub const WAIT: &str = "wait";
/// Tools the model also calls directly: the ones that talk to the user or to other agents.
const DIRECT: [&str; 7] = [
    "question",
    "task",
    "task_output",
    "task_message",
    "task_stop",
    "read_thread",
    "skill",
];
/// How long `exec` runs before it hands back what it has, as Codex Desktop sets it.
pub(crate) const EXEC_YIELD_MS: u64 = 30_000;
/// How long `wait` waits for more, as Codex's `wait` describes it.
pub(crate) const WAIT_YIELD_MS: u64 = 10_000;
/// Running cells a session keeps; starting one more stops the oldest.
const MAX_CELLS: usize = 16;
const PRAGMA: &str = "// @exec:";
/// The largest integer JavaScript holds exactly, the most a pragma field may ask.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

const INTRO: &str = "Run JavaScript code to orchestrate/compose tool calls
- Evaluates the provided JavaScript code in a fresh QuickJS context as an async module.
- All nested tools are available on the global `tools` object, for example `await tools.bash(...)`. Tool names are exposed as normalized JavaScript identifiers, for example `await tools.mcp__ologs__get_profile(...)`.
- Nested tool methods take either a string or an object as their input argument.
- Nested tools resolve to their result as a string; a call that fails rejects with an `Error` whose message is its result. Images a nested tool returns join this call's output by themselves.
- Runs raw JavaScript -- no Node, no file system, no network access, no console.
- Accepts raw JavaScript source text, not JSON, quoted strings, or markdown code fences.
- You may optionally start the tool input with a first-line pragma like `// @exec: {\"yield_time_ms\": 10000, \"max_output_tokens\": 1000}`.
- `yield_time_ms` asks `exec` to yield early if the script is still running. Defaults to 30000 ms.
- `max_output_tokens` sets the token budget for direct `exec` results. Defaults to 10000 tokens.
- When the JS code is fully evaluated, the context's lifetime ends and unawaited promises are silently discarded.";
const HELPERS: &str = "- Global helpers:
- `exit()`: Immediately ends the current script successfully (like an early return from the top level).
- `text(value: string | number | boolean | undefined | null)`: Appends a text item. Non-string values are stringified with `JSON.stringify(...)` when possible.
- `image(imageUrlOrItem: string | { image_url: string } | ImageContent)`: Appends an image item. `image_url` should be a base64-encoded `data:` URL. To forward an MCP tool image, pass an individual `ImageContent` block, for example `image({ type: \"image\", data, mimeType })`.
- `generatedImage(result: { image_url: string; output_hint?: string })`: Appends an image-generation result and its optional output hint. HTTP(S) URLs are not supported.
- `store(key: string, value: any)`: stores a serializable value under a string key for later `exec` calls in the same session.
- `load(key: string)`: returns the stored value for a string key, or `undefined` if it is missing.
- `notify(value: string | number | boolean | undefined | null)`: shows the value to the user at once, while the script runs, and appends it to this call's output. Values are stringified like `text(...)`.
- `setTimeout(callback: () => void, delayMs?: number)`: schedules a callback to run later and returns a timeout id. Pending timeouts do not keep `exec` alive by themselves; await an explicit promise if you need to wait for one.
- `clearTimeout(timeoutId?: number)`: cancels a timeout created by `setTimeout`.
- `ALL_TOOLS`: metadata for the enabled nested tools as `{ name, description }` entries.
- `yield_control()`: yields the accumulated output to the model immediately while the script keeps running.";
const DEFERRED: &str = "Some deferred nested tools may be omitted from this description. They are still available on the global `tools` object and listed in `ALL_TOOLS`.
To find one, filter `ALL_TOOLS` by `name` and `description`.

Tool availability can change between calls.";
const WAIT_DESCRIPTION: &str = "Waits on a yielded `exec` cell and returns new output or completion.
- Use `wait` only after `exec` returns `Script running with cell ID ...`.
- `cell_id` identifies the running `exec` cell to resume.
- `yield_time_ms` controls how long to wait for more output before yielding again. Defaults to 10000 ms.
- `max_tokens` limits how much new output this wait call returns. Defaults to 10000 tokens.
- `terminate: true` stops the running cell; false or omitted waits for output.
- `wait` returns only the new output since the last yield, or the final completion or termination result for that cell.
- If the cell is still running, `wait` may yield again with the same `cell_id`.
- If the cell has already finished, `wait` returns the completed result and closes the cell.";
/// Codex's grammar for `exec`'s freeform input: an optional pragma line, then the source.
const GRAMMAR: &str = r"
start: pragma_source | plain_source
pragma_source: PRAGMA_LINE NEWLINE SOURCE
plain_source: SOURCE

PRAGMA_LINE: /[ \t]*\/\/ @exec:[^\r\n]*/
NEWLINE: /\r?\n/
SOURCE: /[\s\S]+/
";

type Offered = (ToolSpec, Arc<dyn Tool>);

/// What a code-mode tool does when a turn runs it: start a script reaching these tools, or resume one.
pub enum Drive {
    Exec(Arc<Vec<Reach>>),
    Wait,
}

/// `exec` or `wait`. A turn drives them itself (`session::turn`), since their scripts call the turn's tools.
pub(crate) struct CodeTool {
    spec: ToolSpec,
    drive: Drive,
}

impl Tool for CodeTool {
    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    fn ask(&self, _ctx: &Context, _input: &Value) -> Option<Ask> {
        None
    }

    /// Nothing to allow: each call a script makes is asked about as itself.
    fn asks(&self, _ctx: &Context, _input: &Value) -> Vec<Ask> {
        Vec::new()
    }

    fn failed(&self, output: &Output) -> bool {
        output.metadata.state.as_deref() == Some(output::FAILED)
    }

    fn stops_itself(&self) -> bool {
        true
    }

    fn code_mode(&self) -> Option<&Drive> {
        Some(&self.drive)
    }

    fn run<'a>(&'a self, _ctx: &'a Context, _input: Value) -> RunFuture<'a> {
        Box::pin(async { Err(ToolError(format!("`{}` runs only inside a turn", self.spec.name))) })
    }
}

/// A turn's tools as code mode offers them: `exec` and `wait` first, then the rest, which scripts reach and of which
/// the model also calls [`DIRECT`] itself. Returns them with the names the model reaches only through `exec`.
/// Deferred tools stay reachable and in `ALL_TOOLS`, but out of `exec`'s description.
pub(crate) fn offer(tools: Vec<Offered>, deferred: &BTreeSet<String>) -> (Vec<Offered>, BTreeSet<String>) {
    let mut tools: Vec<Offered> = tools
        .into_iter()
        .filter(|(spec, _)| spec.name != EXEC && spec.name != WAIT)
        .collect();
    tools.sort_by(|(left, _), (right, _)| left.name.cmp(&right.name));
    let reach: Vec<Reach> = tools.iter().map(|(spec, _)| reach(spec)).collect();
    let nested = tools
        .iter()
        .map(|(spec, _)| spec.name.clone())
        .filter(|name| !DIRECT.contains(&name.as_str()))
        .collect();

    let exec = CodeTool {
        spec: exec_spec(&reach, deferred),
        drive: Drive::Exec(Arc::new(reach)),
    };
    let wait = CodeTool {
        spec: wait_spec(),
        drive: Drive::Wait,
    };
    let mut offered: Vec<Offered> = vec![(exec.spec(), Arc::new(exec)), (wait.spec(), Arc::new(wait))];
    offered.extend(tools);

    (offered, nested)
}

/// How a script reaches a tool, with the description `exec` and `ALL_TOOLS` give it.
fn reach(spec: &ToolSpec) -> Reach {
    let name = declarations::identifier(&spec.name);
    let (argument, declared) = match spec.freeform() {
        Some(_) => ("input", "string".to_string()),
        None => ("args", declarations::typescript(&spec.parameters())),
    };
    let declaration = format!("{name}({argument}: {declared}): Promise<string>;");

    Reach {
        description: format!(
            "{}\n\nexec tool declaration:\n```ts\ndeclare const tools: {{ {declaration} }};\n```",
            spec.description.trim()
        ),
        bare: bare(spec),
        tool: spec.name.clone(),
        name,
    }
}

/// The field a bare string fills: a freeform tool's input, else the tool's one required property, or its one property
/// when it requires none, when that is a string (`read('a.txt')`, `bash('ls')`).
fn bare(spec: &ToolSpec) -> Option<String> {
    if spec.freeform().is_some() {
        return Some(crate::llm::FREEFORM_INPUT.into());
    }
    let properties = spec.input_schema.get("properties")?.as_object()?;
    let required: Vec<&str> = spec.input_schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let named: Vec<&str> = if required.is_empty() {
        properties.keys().map(String::as_str).collect()
    } else {
        required
    };
    let [name] = named[..] else { return None };

    (properties.get(name)?["type"].as_str() == Some("string")).then(|| name.to_string())
}

fn exec_spec(reach: &[Reach], deferred: &BTreeSet<String>) -> ToolSpec {
    let mut sections = vec![INTRO.to_string(), HELPERS.to_string(), DEFERRED.to_string()];
    sections.extend(reach.iter().filter(|tool| !deferred.contains(&tool.tool)).map(|tool| {
        let heading = if tool.name == tool.tool {
            format!("### `{}`", tool.name)
        } else {
            format!("### `{}` (`{}`)", tool.name, tool.tool)
        };
        format!("{heading}\n{}", tool.description)
    }));

    ToolSpec {
        name: EXEC.into(),
        description: sections.join("\n\n"),
        input_schema: json!({
            "type": "object",
            "properties": { crate::llm::FREEFORM_INPUT: { "type": "string" } },
            "required": [crate::llm::FREEFORM_INPUT],
            FREEFORM: { "type": "grammar", "syntax": "lark", "definition": GRAMMAR },
        }),
    }
}

fn wait_spec() -> ToolSpec {
    ToolSpec {
        name: WAIT.into(),
        description: WAIT_DESCRIPTION.into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "cell_id": { "type": "string", "description": "Identifier of the running exec cell." },
                "max_tokens": {
                    "type": "number",
                    "description": "Output token budget for this wait call. Defaults to 10000 tokens."
                },
                "terminate": {
                    "type": "boolean",
                    "description": "True stops the running exec cell; false or omitted waits for output."
                },
                "yield_time_ms": {
                    "type": "number",
                    "description": "Wait before yielding more output. Defaults to 10000 ms."
                }
            },
            "required": ["cell_id"],
            "additionalProperties": false
        }),
    }
}

/// An `exec` call's source and what its first-line pragma asks.
#[derive(Debug, PartialEq)]
pub(crate) struct Source {
    pub code: String,
    pub yield_time_ms: Option<u64>,
    pub max_output_tokens: Option<usize>,
}

/// Reads `exec`'s input as Codex does: raw JavaScript, optionally led by `// @exec: {...}`.
pub(crate) fn parse_source(input: &str) -> Result<Source, String> {
    if input.trim().is_empty() {
        return Err("exec expects raw JavaScript source text (non-empty). Provide JS only, optionally with first-line `// @exec: {\"yield_time_ms\": 10000, \"max_output_tokens\": 1000}`.".into());
    }
    let (first, rest) = input.split_once('\n').unwrap_or((input, ""));
    let Some(pragma) = first.trim_start().strip_prefix(PRAGMA) else {
        return Ok(Source {
            code: input.into(),
            yield_time_ms: None,
            max_output_tokens: None,
        });
    };
    if rest.trim().is_empty() {
        return Err("exec pragma must be followed by JavaScript source on subsequent lines".into());
    }

    let fields = pragma_fields(pragma.trim())?;
    let number = |key: &str| -> Result<Option<u64>, String> {
        match fields.get(key) {
            None => Ok(None),
            Some(value) => value
                .as_u64()
                .filter(|value| *value <= MAX_SAFE_INTEGER)
                .map(Some)
                .ok_or_else(|| format!("exec pragma field `{key}` must be a non-negative safe integer")),
        }
    };

    Ok(Source {
        code: rest.into(),
        yield_time_ms: number("yield_time_ms")?,
        max_output_tokens: number("max_output_tokens")?.map(|tokens| usize::try_from(tokens).unwrap_or(usize::MAX)),
    })
}

fn pragma_fields(directive: &str) -> Result<serde_json::Map<String, Value>, String> {
    const SHAPE: &str =
        "exec pragma must be a JSON object with supported fields `yield_time_ms` and `max_output_tokens`";
    let value: Value = serde_json::from_str(directive).map_err(|error| {
        format!("exec pragma must be valid JSON with supported fields `yield_time_ms` and `max_output_tokens`: {error}")
    })?;
    let Value::Object(fields) = value else {
        return Err(SHAPE.into());
    };
    if let Some(key) = fields
        .keys()
        .find(|key| !matches!(key.as_str(), "yield_time_ms" | "max_output_tokens"))
    {
        return Err(format!(
            "exec pragma only supports `yield_time_ms` and `max_output_tokens`; got `{key}`"
        ));
    }

    Ok(fields)
}

/// Each session's running cells and the values its scripts `store`.
#[derive(Default)]
pub(crate) struct Cells {
    sessions: Mutex<HashMap<String, SessionCells>>,
}

#[derive(Default)]
struct SessionCells {
    next: u64,
    running: VecDeque<(String, Arc<Cell>)>,
    stored: Arc<Mutex<HashMap<String, String>>>,
}

impl Cells {
    /// Starts a cell running `code`, stopping the session's oldest when it already has [`MAX_CELLS`].
    pub(crate) fn start(&self, session: &str, code: String, reach: &[Reach]) -> (String, Arc<Cell>) {
        let mut sessions = self.sessions.lock().unwrap();
        let cells = sessions.entry(session.into()).or_default();
        cells.next += 1;
        let id = cells.next.to_string();
        if cells.running.len() >= MAX_CELLS
            && let Some((_, oldest)) = cells.running.pop_front()
        {
            oldest.terminate();
        }
        let cell = Arc::new(Cell::start(code, reach, cells.stored.clone()));
        cells.running.push_back((id.clone(), cell.clone()));

        (id, cell)
    }

    pub(crate) fn get(&self, session: &str, id: &str) -> Option<Arc<Cell>> {
        let sessions = self.sessions.lock().unwrap();
        let cells = sessions.get(session)?;

        cells
            .running
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, cell)| cell.clone())
    }

    /// Forgets a cell that ended.
    pub(crate) fn close(&self, session: &str, id: &str) {
        if let Some(cells) = self.sessions.lock().unwrap().get_mut(session) {
            cells.running.retain(|(known, _)| known != id);
        }
    }

    /// Stops every cell the session still runs, at the end of its turn; what its scripts stored stays.
    pub(crate) fn stop_all(&self, session: &str) {
        let Some(cells) = self
            .sessions
            .lock()
            .unwrap()
            .get_mut(session)
            .map(|cells| std::mem::take(&mut cells.running))
        else {
            return;
        };
        for (_, cell) in cells {
            cell.terminate();
        }
    }
}

#[cfg(test)]
mod tests;

//! A tool call's one-line title and subtitle, worded as the web app's `src/ui/tool-labels.ts` words them.

use drift_engine::session::types::{Part, ToolStatus};
use serde_json::{Map, Value};

use crate::i18n::{t, t_with};

/// The most of an unknown tool's arguments its row shows.
const MAX_ARGS_PREVIEW: usize = 120;

#[derive(Default)]
pub struct Label {
    pub title: String,
    /// The title is a command or a tool's own name, set in the code face.
    pub title_mono: bool,
    pub subtitle: String,
    pub mono: bool,
}

/// What one call shows of itself: what it was given, what it recorded, and its output once done.
struct Call<'a> {
    name: &'a str,
    input: Map<String, Value>,
    meta: Map<String, Value>,
    output: &'a str,
    title: Option<&'a str>,
    done: bool,
}

impl Call<'_> {
    fn text(&self, key: &str) -> &str {
        self.input.get(key).and_then(Value::as_str).unwrap_or_default()
    }

    /// ` · 3 files`, with a `+` when the engine cut the list short; nothing when it recorded no count.
    fn count(&self, key: &str, one: &'static str, other: &'static str) -> String {
        counted(self.meta.get(key).and_then(Value::as_u64), self.truncated(), one, other)
    }

    fn truncated(&self) -> bool {
        self.meta.get("truncated").and_then(Value::as_bool).unwrap_or(false)
    }
}

/// None for calls that never show as a row (todo lists).
pub fn label(part: &Part) -> Option<Label> {
    let Part::ToolCall {
        name,
        input,
        status,
        title,
        output,
        metadata,
        ..
    } = part
    else {
        return None;
    };
    if matches!(name.as_str(), "todowrite" | "todoread") {
        return None;
    }
    let meta = metadata
        .as_deref()
        .and_then(|metadata| serde_json::to_value(metadata).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let done = *status == ToolStatus::Done;
    let call = Call {
        name,
        input: normalized(name, input, &meta),
        meta,
        output: output.as_deref().filter(|_| done).unwrap_or_default(),
        title: title.as_deref(),
        done,
    };

    Some(
        context(&call)
            .or_else(|| acting(&call))
            .unwrap_or_else(|| delegated(&call)),
    )
}

/// The input under the names the labels read: file tools name their file `filePath`, a patch its text `patchText`.
fn normalized(name: &str, input: &Value, meta: &Map<String, Value>) -> Map<String, Value> {
    let mut fields = match input {
        Value::Object(fields) => fields.clone(),
        other => Map::from_iter([("value".to_string(), other.clone())]),
    };
    let written = meta
        .get("files")
        .and_then(Value::as_array)
        .and_then(|files| files.iter().find_map(Value::as_str));
    if matches!(name, "read" | "edit" | "write")
        && !fields.contains_key("filePath")
        && let Some(path) = fields.get("path").and_then(Value::as_str)
    {
        let path = written.unwrap_or(path).to_string();
        fields.insert("filePath".into(), path.into());
    }
    if name == "apply_patch"
        && !fields.contains_key("patchText")
        && let Some(patch) = fields.get("patch").cloned()
    {
        fields.insert("patchText".into(), patch);
    }
    fields
}

fn counted(value: Option<u64>, truncated: bool, one: &'static str, other: &'static str) -> String {
    let Some(value) = value else {
        return String::new();
    };
    let count = format!("{value}{}", if truncated { "+" } else { "" });
    let key = if value == 1 { one } else { other };
    format!(" · {}", t_with(key, &[("count", &count)]))
}

fn plain(title: &str, subtitle: String) -> Label {
    Label {
        title: title.into(),
        subtitle,
        ..Default::default()
    }
}

fn mono(title: &str, subtitle: String) -> Label {
    Label {
        mono: true,
        ..plain(title, subtitle)
    }
}

/// The tools that only look: each names what it looked at and how much it found.
fn context(call: &Call) -> Option<Label> {
    Some(match call.name {
        "read" => read(call),
        "list" => {
            let suffix = call.count("count", "drift.count.entry.one", "drift.count.entry.other");
            let path = file_name(call.text("path"));
            plain(t("settings.permissions.tool.list.title"), format!("{path}{suffix}"))
        }
        "glob" => {
            let suffix = call.count("count", "drift.count.file.one", "drift.count.file.other");
            let pattern = call.text("pattern");
            mono(t("settings.permissions.tool.glob.title"), format!("{pattern}{suffix}"))
        }
        "grep" => {
            let suffix = call.count("matches", "drift.count.match.one", "drift.count.match.other");
            let pattern = call.text("pattern");
            mono(t("settings.permissions.tool.grep.title"), format!("{pattern}{suffix}"))
        }
        "websearch" => {
            let suffix = call.count("count", "drift.count.result.one", "drift.count.result.other");
            let query = match call.text("query") {
                "" => call.text("site"),
                query => query,
            };
            plain(t("common.search.placeholder"), format!("{query}{suffix}"))
        }
        _ => return None,
    })
}

/// A read names its file and the lines it showed, or that the file was unchanged since an earlier read.
fn read(call: &Call) -> Label {
    // The output also holds the read's paging note and reminders, so its own count comes first.
    let shown = call.meta.get("shown").and_then(Value::as_u64);
    let lines = shown.or_else(|| (!call.output.is_empty()).then(|| call.output.split('\n').count() as u64));
    let unchanged = call.meta.get("unchanged").and_then(Value::as_bool).unwrap_or(false);
    let suffix = match unchanged {
        true => format!(" · {}", t("drift.tool.read.unchanged")),
        false => counted(
            lines,
            call.truncated(),
            "drift.count.line.one",
            "drift.count.line.other",
        ),
    };
    let path = file_name(call.text("filePath"));

    plain(t("settings.permissions.tool.read.title"), format!("{path}{suffix}"))
}

/// The tools that act on the machine or the web.
fn acting(call: &Call) -> Option<Label> {
    Some(match call.name {
        "bash" => shell(call),
        "edit" | "write" => plain(change_title(call), file_name(call.text("filePath"))),
        "apply_patch" => plain(change_title(call), patch_subtitle(call)),
        "webfetch" => mono(t("drift.tool.fetch"), call.text("url").to_string()),
        "generate_image" => plain(t("drift.tool.generateImage"), call.text("prompt").to_string()),
        _ => return None,
    })
}

/// What the model said a command does, or the command itself when it said nothing.
fn shell(call: &Call) -> Label {
    match (call.text("description").trim(), call.text("command")) {
        ("", "") => plain(t("prompt.mode.shell"), String::new()),
        ("", command) => Label {
            title: command.lines().next().unwrap_or_default().into(),
            title_mono: true,
            ..Default::default()
        },
        (described, _) => plain(described, String::new()),
    }
}

/// What a writing call does to its files, whatever the tool is called: Create, Delete, or Edit for anything else.
fn change_title(call: &Call) -> &'static str {
    let edit = t("settings.permissions.tool.edit.title");
    if call.name == "write" {
        let created = call.meta.get("created").and_then(Value::as_bool) != Some(false);
        return if created { t("drift.tool.create") } else { edit };
    }
    if call.name != "apply_patch" {
        return edit;
    }

    let recorded: Vec<String> = patch_files(call)
        .iter()
        .filter_map(|file| file.get("type").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let kinds = if recorded.is_empty() {
        patch_input_kinds(call)
    } else {
        recorded
    };
    let all = |kind: &str| !kinds.is_empty() && kinds.iter().all(|known| known == kind);
    match (all("add"), all("delete")) {
        (true, _) => t("drift.tool.create"),
        (_, true) => t("drift.tool.delete"),
        _ => edit,
    }
}

/// The files a patch changed, as the engine recorded them once it ran.
fn patch_files<'a>(call: &'a Call) -> Vec<&'a Map<String, Value>> {
    let recorded = call.meta.get("fileChanges").or_else(|| call.meta.get("files"));
    recorded
        .and_then(Value::as_array)
        .map(|files| files.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

/// Each `*** Add File: path` style header of a patch still being written, as `(kind, path)`.
fn patch_headers(call: &Call) -> Vec<(String, String)> {
    let kinds = [("Add", "add"), ("Update", "update"), ("Delete", "delete")];
    call.text("patchText")
        .lines()
        .filter_map(|line| {
            let (verb, path) = line.strip_prefix("*** ")?.split_once(" File: ")?;
            let kind = kinds.iter().find(|(known, _)| *known == verb)?.1;
            Some((kind.to_string(), path.trim().to_string()))
        })
        .collect()
}

fn patch_input_kinds(call: &Call) -> Vec<String> {
    patch_headers(call).into_iter().map(|(kind, _)| kind).collect()
}

/// The one file a patch touches, or how many.
fn patch_subtitle(call: &Call) -> String {
    let files = patch_files(call);
    if let [only] = files.as_slice() {
        let path = only.get("relativePath").or_else(|| only.get("filePath"));
        return file_name(path.and_then(Value::as_str).unwrap_or_default());
    }
    let paths = patch_headers(call);
    if let (true, [(_, only)]) = (files.is_empty(), paths.as_slice()) {
        return file_name(only);
    }

    let count = [files.len(), paths.len()].into_iter().find(|count| *count > 0);
    count.map_or_else(String::new, |count| {
        let key = if count == 1 {
            "drift.count.file.one"
        } else {
            "drift.count.file.other"
        };
        t_with(key, &[("count", &count.to_string())])
    })
}

/// Delegation, questions and everything else, down to a tool this build has never heard of.
fn delegated(call: &Call) -> Label {
    let title_when_done = || call.title.filter(|_| call.done).unwrap_or_default().to_string();
    match call.name {
        "task" => plain(
            &task_heading(call.text("subagent_type"), call.text("description")),
            String::new(),
        ),
        "spawn_thread" => {
            let spawn = t("drift.tool.spawn");
            match call.text("title") {
                "" => plain(spawn, String::new()),
                title => plain(&format!("{spawn} {title}"), String::new()),
            }
        }
        "read_thread" => plain(t("drift.tool.readThread"), title_when_done()),
        "question" => question(call),
        "skill" => match call.text("name") {
            "" => plain(t("prompt.slash.badge.skill"), String::new()),
            name => plain(name, String::new()),
        },
        "report_findings" => plain(t("drift.findings.title"), title_when_done()),
        other => Label {
            title: other.into(),
            title_mono: true,
            subtitle: args_preview(&call.input),
            mono: true,
        },
    }
}

fn question(call: &Call) -> Label {
    let flagged = |fields: &Map<String, Value>| fields.get("async").and_then(Value::as_bool) == Some(true);
    let title = match flagged(&call.meta) || flagged(&call.input) {
        true => t("drift.tool.asyncQuestion"),
        false => t("notification.question.title"),
    };
    let header = call
        .input
        .get("questions")
        .and_then(|questions| questions.get(0))
        .and_then(|first| first.get("header"))
        .and_then(Value::as_str);
    let subtitle = match call.text("question") {
        "" => header.unwrap_or_default(),
        question => question,
    };

    plain(title, subtitle.to_string())
}

pub fn task_heading(agent: &str, description: &str) -> String {
    let label = match agent {
        "" => t("drift.tool.task").to_string(),
        agent => agent_label(agent),
    };
    match description {
        "" => label,
        description => format!("{label} {description}"),
    }
}

/// An agent's name as shown: the built-in ones in the user's language, any other capitalised.
pub fn agent_label(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "build" => t("drift.agent.build").into(),
        "plan" => t("drift.agent.plan").into(),
        "general" => t("drift.agent.general").into(),
        "explore" => t("drift.agent.explore").into(),
        _ => {
            let mut chars = name.chars();
            chars
                .next()
                .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
        }
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|piece| !piece.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// `key=value` for each argument, cut short.
fn args_preview(input: &Map<String, Value>) -> String {
    let joined = input
        .iter()
        .map(|(key, value)| match value {
            Value::String(text) => format!("{key}={text}"),
            other => format!("{key}={other}"),
        })
        .collect::<Vec<_>>()
        .join("  ");
    if joined.chars().count() <= MAX_ARGS_PREVIEW {
        return joined;
    }
    let cut: String = joined.chars().take(MAX_ARGS_PREVIEW).collect();
    format!("{cut}...")
}

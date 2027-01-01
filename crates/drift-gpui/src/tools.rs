//! A tool call as its row shows it: what it was given, what it recorded, and the title and subtitle the web
//! app's `src/ui/tool-labels.ts` words for it.

use drift_types::session::{MetadataFile, Part, ToolFileChange, ToolMetadata, ToolStatus};
use serde_json::Value;

use crate::i18n::{t, t_with};

/// The most of an unknown tool's arguments its row shows.
const MAX_ARGS_PREVIEW: usize = 120;

/// What a writing call did to its files, by its title.
const CREATED: &str = "drift.tool.create";
const DELETED: &str = "drift.tool.delete";
const EDITED: &str = "settings.permissions.tool.edit.title";

/// The icon of each tool whose kind's would not say what it does.
const ICONS: [(&str, &[&str]); 16] = [
    ("icons/file-text.svg", &["read"]),
    ("icons/folder-open.svg", &["list"]),
    ("icons/folder-search.svg", &["glob"]),
    ("icons/search.svg", &["grep"]),
    ("icons/activity.svg", &["process"]),
    ("icons/app-window.svg", &["browser"]),
    ("icons/image.svg", &["save_image", "generate_image"]),
    ("icons/book-open.svg", &["skill"]),
    (
        "icons/bot.svg",
        &[
            "task",
            "task_output",
            "task_message",
            "task_stop",
            "manage_subagents",
            "define_subagent",
        ],
    ),
    ("icons/messages-square.svg", &["spawn_thread", "read_thread"]),
    ("icons/circle-question-mark.svg", &["question"]),
    ("icons/list-checks.svg", &["report_findings"]),
    ("icons/clock.svg", &["schedule"]),
    ("icons/lock.svg", &["lock"]),
    (
        "icons/git-branch.svg",
        &["worktree_create", "worktree_list", "worktree_remove", "session_move"],
    ),
    ("icons/plug.svg", &["mcp_resources", "mcp_read_resource"]),
];

#[derive(Default)]
pub struct Label {
    pub title: String,
    /// The title is a command, set in the code face.
    pub title_mono: bool,
    /// A tool with no wording of its own: its row says "Called" and this name.
    pub called: Option<String>,
    pub subtitle: String,
    pub mono: bool,
}

/// Which of the grouping settings covers a row: a call by its tool, or what the conversation was told between calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Commands,
    Edits,
    Fetches,
    Mcp,
    Other,
    /// Subagents started, what they write while at work, and how they ended.
    Agents,
    Messages,
    Results,
    /// Background commands that ended.
    Exits,
    /// Changed instructions, a restart, and what plugins add.
    Notices,
    Thinking,
}

impl Kind {
    pub const ALL: [Self; 11] = [
        Self::Commands,
        Self::Edits,
        Self::Fetches,
        Self::Mcp,
        Self::Other,
        Self::Agents,
        Self::Messages,
        Self::Results,
        Self::Exits,
        Self::Notices,
        Self::Thinking,
    ];

    /// The kind's name in the dictionary's keys.
    pub fn key(self) -> &'static str {
        match self {
            Self::Commands => "commands",
            Self::Edits => "edits",
            Self::Fetches => "fetches",
            Self::Mcp => "mcp",
            Self::Other => "other",
            Self::Agents => "agents",
            Self::Messages => "messages",
            Self::Results => "results",
            Self::Exits => "exits",
            Self::Notices => "notices",
            Self::Thinking => "thinking",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Commands => "icons/square-terminal.svg",
            Self::Edits => "icons/pencil.svg",
            Self::Fetches => "icons/globe.svg",
            Self::Mcp => "icons/plug.svg",
            Self::Other => "icons/wrench.svg",
            Self::Agents | Self::Messages | Self::Results => "icons/layers.svg",
            Self::Exits => "icons/code.svg",
            Self::Notices => "icons/info.svg",
            Self::Thinking => "icons/brain.svg",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Call<'a> {
    pub name: &'a str,
    pub input: &'a Value,
    pub meta: Option<&'a ToolMetadata>,
    pub status: ToolStatus,
    output: Option<&'a str>,
    title: Option<&'a str>,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
}

impl<'a> Call<'a> {
    pub fn of(part: &'a Part) -> Option<Self> {
        let Part::ToolCall {
            name,
            input,
            status,
            title,
            output,
            metadata,
            started_at,
            finished_at,
            ..
        } = part
        else {
            return None;
        };
        Some(Self {
            name,
            input,
            meta: metadata.as_deref(),
            status: *status,
            output: output.as_deref(),
            title: title.as_deref(),
            started_at: *started_at,
            finished_at: *finished_at,
        })
    }

    /// An argument as text, under the names the rows read: file tools name their file `filePath` whatever the
    /// model called it, and a patch its text `patchText`.
    pub fn text(&self, key: &str) -> &'a str {
        let given = |key: &str| self.input.get(key).and_then(Value::as_str);
        let found = match key {
            "filePath" => given(key).or_else(|| self.file_asked()),
            "patchText" => given(key).or_else(|| given("patch")),
            _ => given(key),
        };
        found.unwrap_or_default()
    }

    /// The file a read, edit or write was asked for as `path`, as the engine recorded it when it did.
    fn file_asked(&self) -> Option<&'a str> {
        if !matches!(self.name, "read" | "edit" | "write") {
            return None;
        }
        let asked = self.input.get("path").and_then(Value::as_str)?;
        let written = self.meta.and_then(|meta| meta.files.as_deref()).and_then(|files| {
            files.iter().find_map(|file| match file {
                MetadataFile::Path(path) => Some(path.as_str()),
                MetadataFile::Imported(_) => None,
            })
        });
        Some(written.unwrap_or(asked))
    }

    pub fn active(&self) -> bool {
        matches!(self.status, ToolStatus::Running | ToolStatus::Pending)
    }

    pub fn failed(&self) -> bool {
        matches!(self.status, ToolStatus::Error | ToolStatus::Denied)
    }

    /// What the call returned, or said went wrong; what it has printed so far while it runs.
    pub fn output(&self) -> &'a str {
        let so_far = || self.meta.and_then(|meta| meta.output.as_deref());
        match self.active() {
            true => so_far().unwrap_or_default(),
            false => self.output.unwrap_or_default(),
        }
    }

    /// Todo lists never show as a row.
    pub fn hidden(&self) -> bool {
        matches!(self.name, "todowrite" | "todoread")
    }

    /// Reads, searches and listings: looking, which folds into one "explored" row.
    pub fn explores(&self) -> bool {
        matches!(self.name, "read" | "glob" | "grep" | "list")
    }

    /// The grouping setting that covers this tool; `None` for those that never group. An unknown name is an MCP tool.
    pub fn kind(&self) -> Option<Kind> {
        Some(match self.name {
            "bash" | "exec" | "wait" => Kind::Commands,
            "edit" | "write" | "apply_patch" => Kind::Edits,
            "webfetch" | "websearch" | "search_web" => Kind::Fetches,
            "update_focus" | "list_plugin_accounts" | "search_marketplace" => Kind::Other,
            "task" => Kind::Agents,
            "read" | "glob" | "grep" | "list" | "spawn_thread" | "question" | "report_findings" | "todowrite"
            | "todoread" => return None,
            name if own_icon(name).is_some() => Kind::Other,
            _ => Kind::Mcp,
        })
    }

    pub fn icon(&self) -> &'static str {
        match self.kind().filter(|kind| *kind == Kind::Edits).map(|_| self.change()) {
            Some(CREATED) => return "icons/file-plus.svg",
            Some(DELETED) => return "icons/trash.svg",
            _ => {}
        }
        own_icon(self.name).unwrap_or_else(|| self.kind().unwrap_or(Kind::Other).icon())
    }

    /// The files a patch changed, as the engine recorded them once it ran.
    pub fn file_changes(&self) -> &'a [ToolFileChange] {
        self.meta
            .and_then(|meta| meta.file_changes.as_deref())
            .unwrap_or_default()
    }

    /// The change the call made to its one file, as a unified diff.
    pub fn diff(&self) -> Option<&'a str> {
        let recorded = self.meta.and_then(|meta| meta.diff.as_deref());
        let only = match (self.name, self.file_changes()) {
            ("apply_patch", [only]) => Some(only.patch.as_str()),
            _ => None,
        };
        recorded.or(only).filter(|diff| !diff.trim().is_empty())
    }

    /// The files a writing call changes, for counting files rather than calls.
    pub fn edited_paths(&self) -> Vec<&'a str> {
        let recorded: Vec<&str> = self.file_changes().iter().map(|file| file.file_path.as_str()).collect();
        if !recorded.is_empty() {
            return recorded;
        }
        let named: Vec<&str> = self.patch_headers().into_iter().map(|(_, path)| path).collect();
        if !named.is_empty() {
            return named;
        }
        Some(self.text("filePath"))
            .filter(|path| !path.is_empty())
            .into_iter()
            .collect()
    }

    /// Each `*** Add File: path` style header of a patch still being written, as `(kind, path)`.
    fn patch_headers(&self) -> Vec<(&'static str, &'a str)> {
        let kinds = [("Add", "add"), ("Update", "update"), ("Delete", "delete")];
        self.text("patchText")
            .lines()
            .filter_map(|line| {
                let (verb, path) = line.strip_prefix("*** ")?.split_once(" File: ")?;
                let kind = kinds.iter().find(|(known, _)| *known == verb)?.1;
                Some((kind, path.trim()))
            })
            .collect()
    }

    fn truncated(&self) -> bool {
        self.meta.and_then(|meta| meta.truncated).unwrap_or(false)
    }

    /// ` · 3 files`, with a `+` when the engine cut the list short; nothing when it recorded no count.
    fn count(&self, value: Option<usize>, one: &'static str, other: &'static str) -> String {
        counted(value, self.truncated(), one, other)
    }

    fn recorded_count(&self) -> Option<usize> {
        self.meta.and_then(|meta| meta.count)
    }

    pub fn label(&self) -> Label {
        self.context()
            .or_else(|| self.acting())
            .unwrap_or_else(|| self.delegated())
    }

    /// The tools that only look: each names what it looked at and how much it found.
    fn context(&self) -> Option<Label> {
        Some(match self.name {
            "read" => self.read(),
            "list" => {
                let suffix = self.count(
                    self.recorded_count(),
                    "drift.count.entry.one",
                    "drift.count.entry.other",
                );
                let path = file_name(self.text("path"));
                plain(t("settings.permissions.tool.list.title"), format!("{path}{suffix}"))
            }
            "glob" => {
                let suffix = self.count(self.recorded_count(), "drift.count.file.one", "drift.count.file.other");
                let pattern = self.text("pattern");
                mono(t("settings.permissions.tool.glob.title"), format!("{pattern}{suffix}"))
            }
            "grep" => {
                let matches = self
                    .meta
                    .and_then(|meta| meta.extra.get("matches"))
                    .and_then(Value::as_u64);
                let suffix = self.count(
                    matches.map(|matches| matches as usize),
                    "drift.count.match.one",
                    "drift.count.match.other",
                );
                let pattern = self.text("pattern");
                mono(t("settings.permissions.tool.grep.title"), format!("{pattern}{suffix}"))
            }
            "websearch" => {
                let suffix = self.count(
                    self.recorded_count(),
                    "drift.count.result.one",
                    "drift.count.result.other",
                );
                let query = match self.text("query") {
                    "" => self.text("site"),
                    query => query,
                };
                plain(t("common.search.placeholder"), format!("{query}{suffix}"))
            }
            _ => return None,
        })
    }

    /// A read names its file and the lines it showed, or that the file was unchanged since an earlier read. A picture
    /// has no lines.
    fn read(&self) -> Label {
        // The output also holds the read's paging note and reminders, so its own count comes first.
        let shown = self.meta.and_then(|meta| meta.shown);
        let output = self
            .output
            .filter(|_| self.status == ToolStatus::Done)
            .unwrap_or_default();
        let pictured = self
            .meta
            .and_then(|meta| meta.images.as_ref())
            .is_some_and(|images| !images.is_empty());
        let lines = shown
            .or_else(|| (!output.is_empty()).then(|| output.split('\n').count()))
            .filter(|_| !pictured);
        let unchanged = self.meta.and_then(|meta| meta.unchanged).unwrap_or(false);
        let suffix = match unchanged {
            true => format!(" · {}", t("drift.tool.read.unchanged")),
            false => counted(
                lines,
                self.truncated(),
                "drift.count.line.one",
                "drift.count.line.other",
            ),
        };
        let path = file_name(self.text("filePath"));

        plain(t("settings.permissions.tool.read.title"), format!("{path}{suffix}"))
    }

    /// The tools that act on the machine or the web.
    fn acting(&self) -> Option<Label> {
        Some(match self.name {
            "bash" => self.shell(),
            "edit" | "write" => plain(self.change_title(), file_name(self.text("filePath"))),
            "apply_patch" => plain(self.change_title(), self.patch_subtitle()),
            "webfetch" => mono(t("drift.tool.fetch"), self.text("url").to_string()),
            "generate_image" => plain(t("drift.tool.generateImage"), self.text("prompt").to_string()),
            "exec" => plain(t("drift.tool.script"), self.script_summary().to_string()),
            "wait" => plain(t("drift.tool.scriptWait"), self.title.unwrap_or_default().to_string()),
            _ => return None,
        })
    }

    /// What the model said a command does, or the command itself when it said nothing.
    pub fn command_label(&self) -> (&'a str, bool) {
        match self.text("description").trim() {
            "" => (self.text("command"), true),
            described => (described, false),
        }
    }

    /// The JavaScript an `exec` call runs, without the `// @exec:` line that sets its limits.
    pub fn script(&self) -> &'a str {
        let source = self.text("input");
        match source.split_once('\n') {
            Some((first, rest)) if first.trim_start().starts_with("// @exec:") => rest,
            _ => source,
        }
    }

    /// A heading written by the model, never the JavaScript itself.
    fn script_summary(&self) -> &'a str {
        self.script()
            .trim_start()
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("//"))
            .map(str::trim)
            .unwrap_or_default()
    }

    fn shell(&self) -> Label {
        match self.command_label() {
            ("", _) => plain(t("prompt.mode.shell"), String::new()),
            (command, true) => Label {
                title: command.lines().next().unwrap_or_default().into(),
                title_mono: true,
                ..Default::default()
            },
            (described, false) => plain(described, String::new()),
        }
    }

    /// What a writing call does to its files, whatever the tool is called, as its title's key: created, deleted, or edited for anything else.
    fn change(&self) -> &'static str {
        if self.name == "write" {
            let created = self.meta.and_then(|meta| meta.created) != Some(false);
            return if created { CREATED } else { EDITED };
        }
        if self.name != "apply_patch" {
            return EDITED;
        }

        let recorded: Vec<&str> = self.file_changes().iter().map(|file| file.kind.as_str()).collect();
        let kinds = match recorded.is_empty() {
            true => self.patch_headers().into_iter().map(|(kind, _)| kind).collect(),
            false => recorded,
        };
        let all = |kind: &str| !kinds.is_empty() && kinds.iter().all(|known| *known == kind);
        match (all("add"), all("delete")) {
            (true, _) => CREATED,
            (_, true) => DELETED,
            _ => EDITED,
        }
    }

    fn change_title(&self) -> &'static str {
        t(self.change())
    }

    /// The one file a patch touches, or how many.
    fn patch_subtitle(&self) -> String {
        let files = self.file_changes();
        if let [only] = files {
            let path = match only.relative_path.as_str() {
                "" => &only.file_path,
                relative => relative,
            };
            return file_name(path);
        }
        let paths = self.patch_headers();
        if let (true, [(_, only)]) = (files.is_empty(), paths.as_slice()) {
            return file_name(only);
        }

        let count = [files.len(), paths.len()].into_iter().find(|count| *count > 0);
        count.map_or_else(String::new, |count| {
            let key = match count {
                1 => "drift.count.file.one",
                _ => "drift.count.file.other",
            };
            t_with(key, &[("count", &count.to_string())])
        })
    }

    /// Delegation, questions and everything else, down to a tool this build has never heard of.
    fn delegated(&self) -> Label {
        let done = self.status == ToolStatus::Done;
        let title_when_done = || self.title.filter(|_| done).unwrap_or_default().to_string();
        match self.name {
            "task" => plain(
                &task_heading(self.text("subagent_type"), self.text("description")),
                String::new(),
            ),
            "spawn_thread" => {
                let spawn = t("drift.tool.spawn");
                match self.text("title") {
                    "" => plain(spawn, String::new()),
                    title => plain(&format!("{spawn} {title}"), String::new()),
                }
            }
            "read_thread" => plain(t("drift.tool.readThread"), title_when_done()),
            "question" => self.question(),
            "skill" if self.meta.and_then(|meta| meta.reason.as_deref()) == Some("already_loaded") => {
                plain(self.text("name"), t("drift.findings.outcome.skipped").to_string())
            }
            "skill" => match self.text("name") {
                "" => plain(t("prompt.slash.badge.skill"), String::new()),
                name => plain(name, String::new()),
            },
            "report_findings" => plain(t("drift.findings.title"), title_when_done()),
            other => Label {
                called: Some(other.into()),
                subtitle: args_preview(self.input),
                mono: true,
                ..Default::default()
            },
        }
    }

    fn question(&self) -> Label {
        let asked_async = self.meta.and_then(|meta| meta.asynchronous) == Some(true)
            || self.input.get("async").and_then(Value::as_bool) == Some(true);
        let title = match asked_async {
            true => t("drift.tool.asyncQuestion"),
            false => t("notification.question.title"),
        };
        let header = self
            .input
            .get("questions")
            .and_then(|questions| questions.get(0))
            .and_then(|first| first.get("header"))
            .and_then(Value::as_str);
        let subtitle = match self.text("question") {
            "" => header.unwrap_or_default(),
            question => question,
        };

        plain(title, subtitle.to_string())
    }
}

fn own_icon(name: &str) -> Option<&'static str> {
    let mut icons = ICONS.iter();
    icons.find(|(_, tools)| tools.contains(&name)).map(|(icon, _)| *icon)
}

fn counted(value: Option<usize>, truncated: bool, one: &'static str, other: &'static str) -> String {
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
        _ => capitalized(name),
    }
}

pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

pub fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|piece| !piece.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// `key=value` for each argument, cut short.
fn args_preview(input: &Value) -> String {
    let Some(fields) = input.as_object() else {
        return String::new();
    };
    let joined = fields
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drifts_own_tools_are_not_counted_as_mcp_and_say_what_they_are() {
        let input = serde_json::json!({});
        let call = |name| Call {
            name,
            input: &input,
            meta: None,
            status: ToolStatus::Done,
            output: None,
            title: None,
            started_at: None,
            finished_at: None,
        };
        for name in [
            "lock",
            "browser",
            "schedule",
            "task_message",
            "worktree_list",
            "mcp_resources",
        ] {
            assert_eq!(call(name).kind(), Some(Kind::Other), "{name}");
            assert_ne!(call(name).icon(), Kind::Other.icon(), "{name}");
        }
        assert_eq!(call("context7_query-docs").kind(), Some(Kind::Mcp));
        assert_eq!(call("context7_query-docs").icon(), Kind::Mcp.icon());
        assert_eq!(call("bash").icon(), Kind::Commands.icon());
        assert_ne!(call("write").icon(), call("edit").icon());
    }

    #[test]
    fn a_read_counts_lines_but_not_a_pictures() {
        let read = |meta: Value| {
            let part: Part = serde_json::from_value(serde_json::json!({
                "type": "tool_call", "callId": "c", "name": "read", "input": { "filePath": "a/shot.png" },
                "status": "done", "output": "one", "metadata": meta,
            }))
            .unwrap();
            Call::of(&part).unwrap().label().subtitle
        };
        assert_eq!(read(serde_json::json!({})), "shot.png · 1 line");
        assert_eq!(
            read(serde_json::json!({ "images": [{ "hash": "h", "mime": "image/png" }] })),
            "shot.png"
        );
    }

    #[test]
    fn a_script_row_keeps_javascript_in_the_details() {
        let source = "// @exec: {\"yield_time_ms\": 1000}\n// Read both\n\nconst a = await tools.read('a');\ntext(a);";
        let part: Part = serde_json::from_value(serde_json::json!({
            "type": "tool_call", "callId": "c", "name": "exec", "input": { "input": source }, "status": "done",
        }))
        .unwrap();
        let call = Call::of(&part).unwrap();

        assert!(call.script().starts_with("// Read both"), "{}", call.script());
        assert_eq!(call.label().subtitle, "Read both");
        let raw = serde_json::json!({"input": "await tools.bash({ command: 'ls' })"});
        assert!(Call { input: &raw, ..call }.label().subtitle.is_empty());
        assert_eq!(call.kind(), Some(Kind::Commands));
    }
}

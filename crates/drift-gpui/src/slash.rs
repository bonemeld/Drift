//! Typing `/` at the start of the composer lists commands: Drift's own and the workspace's. Picking one runs it,
//! or fills it in when it still wants words after it; a command with choices lists those next.

use drift_types::config::command::Command as WorkspaceCommand;
use drift_types::session::Visibility;
use drift_types::session::compaction::ModelChoice;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _,
};

use crate::app::Shell;
use crate::design::{Cut as _, color, corner_px, motion, px, slim, text_px, type_};
use crate::i18n::{t, t_with};
use crate::transcript::Undo;

#[derive(Clone)]
pub struct Preset {
    /// What the choice puts after the command.
    pub value: String,
    pub label: String,
    pub description: String,
    /// Picking it runs the command at once; else it is filled in to be added to.
    pub execute: bool,
}

#[derive(Clone)]
pub struct Command {
    pub name: String,
    pub description: String,
    pub usage: Option<String>,
    /// Only with a conversation open.
    pub needs_session: bool,
    /// Only in a conversation the engine still runs: not a subagent's transcript, not an archived one.
    pub needs_live: bool,
    /// Picking it fills it in rather than running it bare.
    pub required_args: bool,
    pub presets: Vec<Preset>,
    /// The workspace's own, which the engine expands into a prompt.
    pub engine: bool,
}

impl Command {
    pub fn builtin(name: &str, description: &'static str, needs_session: bool) -> Self {
        Self {
            name: name.into(),
            description: t(description).into(),
            usage: None,
            needs_session,
            needs_live: false,
            required_args: false,
            presets: Vec::new(),
            engine: false,
        }
    }

    /// One that wants words after it, shown as `usage`.
    fn asking(name: &str, description: &'static str, usage: &str, live: bool) -> Self {
        Self {
            usage: Some(usage.into()),
            required_args: true,
            needs_live: live,
            ..Self::builtin(name, description, true)
        }
    }

    /// Its choices that start with what is typed after it.
    pub fn presets_for(&self, typed: &str) -> Vec<Preset> {
        let typed = typed.to_lowercase();
        self.presets
            .iter()
            .filter(|preset| preset.value.trim().to_lowercase().starts_with(&typed))
            .cloned()
            .collect()
    }
}

/// A draft that starts with one `/`: the command's name as typed so far, and what follows it.
pub struct Parsed<'a> {
    pub query: &'a str,
    pub args: &'a str,
    /// A space follows the name, so it is no longer being typed.
    pub separated: bool,
}

pub fn parse(draft: &str) -> Option<Parsed<'_>> {
    let body = draft.strip_prefix('/').filter(|body| !body.starts_with('/'))?;
    Some(match body.find(char::is_whitespace) {
        None => Parsed {
            query: body,
            args: "",
            separated: false,
        },
        Some(space) => Parsed {
            query: &body[..space],
            args: body[space..].trim(),
            separated: true,
        },
    })
}

fn fork() -> Command {
    let preset = |value: &str, label: &'static str, description: &'static str| Preset {
        value: value.into(),
        label: t(label).into(),
        description: t(description).into(),
        execute: true,
    };
    Command {
        usage: Some("[active|all]".into()),
        presets: vec![
            preset(
                "active",
                "drift.slash.fork.active",
                "drift.slash.fork.active.description",
            ),
            preset("all", "drift.slash.fork.all", "drift.slash.fork.all.description"),
        ],
        ..Command::builtin("fork", "drift.slash.fork", true)
    }
}

/// What the open conversation allows: a command needing one, or a live one, is offered only then.
#[derive(Clone, Copy)]
pub struct Open {
    pub session: bool,
    pub live: bool,
}

/// `/busy`: a count of subagents to keep working, or off.
fn busy() -> Command {
    let off = Preset {
        value: "off".into(),
        label: t("drift.slash.busy.off").into(),
        description: t("drift.slash.busy.off.description").into(),
        execute: true,
    };
    Command {
        presets: vec![off],
        ..Command::asking("busy", "drift.slash.busy", "<count|off>", true)
    }
}

/// Every command there is now, Drift's own first, those needing a conversation only with one open.
pub fn all(workspace: &[WorkspaceCommand], open: Open, account: Option<Command>) -> Vec<Command> {
    let builtins = [
        Command::builtin("new", "command.session.new", false),
        fork(),
        Command::asking("spawn", "drift.slash.spawn", "<instruction>", false),
        Command::asking("subagent", "drift.slash.subagent", "[seq|async] [model] <prompt>", true),
        Command::asking("btw", "drift.slash.btw", "<question>", false),
        busy(),
        Command::builtin("archive", "command.session.archive", true),
        Command::builtin("undo", "command.session.undo.description", true),
        Command::builtin("redo", "command.session.redo.description", true),
        Command::builtin("compact", "command.session.compact.description", true),
        Command::builtin("theme", "command.theme.cycle", false),
        Command::builtin("mcp", "drift.slash.mcp", false),
    ];
    let own = workspace.iter().map(|command| Command {
        name: command.name.clone(),
        description: match command.description.as_str() {
            "" => t("drift.slash.workspaceCommand").into(),
            description => description.into(),
        },
        usage: command.usage.clone(),
        needs_session: false,
        needs_live: false,
        required_args: false,
        presets: command
            .subcommands
            .iter()
            .map(|choice| Preset {
                value: format!("{} ", choice.name),
                label: choice.name.clone(),
                description: choice.description.clone(),
                execute: false,
            })
            .collect(),
        engine: true,
    });
    builtins
        .into_iter()
        .chain(account)
        .chain(own)
        .filter(|command| open.session || !command.needs_session)
        .filter(|command| open.live || !command.needs_live)
        .collect()
}

/// The commands whose names start with `query`.
pub fn matching(all: Vec<Command>, query: &str) -> Vec<Command> {
    let query = query.to_lowercase();
    all.into_iter()
        .filter(|command| command.name.to_lowercase().starts_with(&query))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn a_draft_is_a_command_when_it_starts_with_one_slash() {
        let typed = parse("/fork al").unwrap();
        assert_eq!((typed.query, typed.args, typed.separated), ("fork", "al", true));
        let typing = parse("/com").unwrap();
        assert_eq!((typing.query, typing.separated), ("com", false));
        assert!(parse("//comment").is_none());
        assert!(parse("hello /fork").is_none());
    }
}

/// Where the menu is: the highlighted row, and whether Escape put it away until the next edit.
#[derive(Default)]
pub struct SlashState {
    pub cursor: usize,
    pub dismissed: bool,
    pub list: ScrollHandle,
}

/// What the menu shows for the draft now.
pub struct Menu {
    /// The commands whose names start with what is typed.
    pub matches: Vec<Command>,
    /// The command the draft has settled on, once a space follows its name.
    pub fixed: Option<Command>,
    /// The fixed command's choices that fit what follows it.
    pub presets: Vec<Preset>,
    pub args: String,
}

impl Menu {
    /// Whether the list is up; a settled command with nothing to list or explain still takes Enter.
    pub fn open(&self) -> bool {
        let explains = self.fixed.as_ref().is_some_and(|fixed| fixed.usage.is_some());
        !self.matches.is_empty() && (self.fixed.is_none() || !self.presets.is_empty() || explains)
    }

    /// How many rows the cursor moves over.
    fn rows(&self) -> usize {
        match self.fixed {
            Some(_) => self.presets.len().max(1),
            None => self.matches.len(),
        }
    }
}

impl Shell {
    pub fn slash_menu(&self, cx: &App) -> Option<Menu> {
        if self.slash.dismissed {
            return None;
        }
        let draft = self.composer.read(cx).value();
        let parsed = parse(&draft)?;
        let workspace = self.selected_workspace.as_ref().and_then(|id| self.commands.get(id));
        let session_id = self.transcript.read(cx).session_id();
        let account = self.account_command(session_id);
        let session = session_id.map(|id| self.session(id));
        let open = Open {
            session: session.is_some(),
            // A subagent's transcript, or a conversation the window does not list, is not one to steer.
            live: session.is_none_or(|known| {
                known.is_some_and(|known| known.visibility == Visibility::Sibling && known.archived_at.is_none())
            }),
        };
        let matches = matching(
            all(workspace.map_or(&[][..], Vec::as_slice), open, account),
            parsed.query,
        );
        let fixed = parsed
            .separated
            .then(|| {
                matches
                    .iter()
                    .find(|command| command.name.eq_ignore_ascii_case(parsed.query))
            })
            .flatten()
            .cloned();
        // Once a choice is made and a space follows it, its target is being typed and the list gets out of the way.
        let choosing = !parsed.args.contains(char::is_whitespace) && !(draft.ends_with(' ') && !parsed.args.is_empty());
        let presets = match (&fixed, choosing) {
            (Some(fixed), true) => fixed.presets_for(parsed.args),
            _ => Vec::new(),
        };
        Some(Menu {
            matches,
            fixed,
            presets,
            args: parsed.args.to_string(),
        })
    }

    /// The draft changed: the menu starts over at its first row.
    pub fn slash_edited(&mut self, cx: &mut Context<Self>) {
        self.slash.cursor = 0;
        self.slash.dismissed = false;
        cx.notify();
    }

    pub fn slash_step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(menu) = self.slash_menu(cx) else {
            return;
        };
        self.slash.cursor = self.slash.cursor.saturating_add_signed(by).min(menu.rows() - 1);
        self.slash.list.scroll_to_item(self.slash.cursor);
        cx.notify();
    }

    /// Tab: fills in the highlighted command, or the highlighted choice of a settled one.
    pub fn slash_complete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.slash_menu(cx) else {
            return;
        };
        let at = self.slash.cursor;
        match (
            &menu.fixed,
            menu.matches.get(at.min(menu.matches.len().saturating_sub(1))),
        ) {
            (Some(fixed), _) => {
                if let Some(preset) = menu.presets.get(at.min(menu.presets.len().saturating_sub(1))) {
                    self.fill(&format!("/{} {}", fixed.name, preset.value), window, cx);
                }
            }
            (None, Some(command)) => self.fill(&format!("/{} {}", command.name, menu.args), window, cx),
            (None, None) => {}
        }
    }

    /// Enter with a command in the draft: runs it, or fills it in when it still wants more. `false` leaves the
    /// draft to be sent as it is.
    pub fn slash_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.slash_menu(cx) else {
            return false;
        };
        let at = self.slash.cursor;
        match menu.fixed.clone() {
            None => match menu.matches.get(at.min(menu.matches.len().saturating_sub(1))).cloned() {
                Some(command) => self.slash_pick(command, menu.args, window, cx),
                None => return false,
            },
            Some(fixed) if !menu.presets.is_empty() => {
                let preset = menu.presets[at.min(menu.presets.len() - 1)].clone();
                self.slash_pick_preset(fixed, preset, window, cx);
            }
            Some(fixed) if !menu.args.is_empty() || !fixed.required_args => {
                self.slash_pick(fixed, menu.args, window, cx);
            }
            Some(_) => return false,
        }
        true
    }

    /// Runs a command, or fills in its name and waits when it wants words after it.
    fn slash_pick(&mut self, command: Command, args: String, window: &mut Window, cx: &mut Context<Self>) {
        let wants_more = command.required_args || !command.presets.is_empty() || command.usage.is_some();
        if wants_more && args.is_empty() {
            return self.fill(&format!("/{} ", command.name), window, cx);
        }
        self.fill("", window, cx);
        self.run_slash(&command, args, window, cx);
    }

    fn slash_pick_preset(&mut self, command: Command, preset: Preset, window: &mut Window, cx: &mut Context<Self>) {
        if !preset.execute {
            return self.fill(&format!("/{} {}", command.name, preset.value), window, cx);
        }
        self.fill("", window, cx);
        self.run_slash(&command, preset.value.trim().to_string(), window, cx);
    }

    /// Puts `text` in the composer with the caret after it.
    fn fill(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_draft(text, None, window, cx);
    }

    fn run_slash(&mut self, command: &Command, args: String, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        if command.engine {
            return self.run_workspace_command(command.name.clone(), args, window, cx);
        }
        let open = self.open_session(cx);
        match (command.name.as_str(), open) {
            ("new", _) => match self.selected_workspace.clone() {
                Some(workspace) => self.new_chat(workspace, window, cx),
                None => self.open(None, window, cx),
            },
            ("theme", _) => self.cycle_theme(cx),
            ("mcp", _) => self.open_settings(crate::settings::Section::Mcp, window, cx),
            ("fork", Some(_)) if !matches!(args.to_lowercase().as_str(), "" | "active" | "all") => {
                self.inform(t("drift.slash.fork.invalid").into(), cx);
            }
            ("fork", Some(_)) => self.fork(None, window, cx),
            ("spawn", Some(_)) if args.trim().is_empty() => self.inform(t("drift.slash.spawn.required").into(), cx),
            ("spawn", Some(session)) => self.spawn_thread(session, args, window, cx),
            ("archive", Some(session)) => self.archive(session, window, cx),
            ("undo", Some(_)) => {
                let prompt = self.transcript.read(cx).last_prompt();
                if let Some((message_id, text)) = prompt {
                    let undo = Undo {
                        message_id,
                        keep_files: false,
                        text,
                    };
                    self.revert(&undo, window, cx);
                }
            }
            ("redo", Some(session)) => {
                let marker = self.session(&session).and_then(|session| session.revert.as_ref());
                if let Some(marker) = marker.map(|revert| revert.message_id.clone()) {
                    self.restore(&marker, window, cx);
                }
            }
            ("compact", Some(session)) => self.compact(session, cx),
            ("subagent", Some(session)) => self.start_subagent(session, args, cx),
            ("btw", Some(session)) => self.ask_aside(session, args, cx),
            ("busy", Some(session)) => self.keep_busy(session, &args, cx),
            ("account", open) => self.set_chat_account(open, &args, cx),
            _ => {}
        }
    }

    fn start_subagent(&mut self, session: String, args: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.start_subagent(&session, args.trim()).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    /// `/busy 12` keeps twelve of the chat's background subagents working; `/busy off` stops counting.
    fn keep_busy(&mut self, session: String, args: &str, cx: &mut Context<Self>) {
        let most = drift_types::task::MAX_BACKGROUND_LIMIT;
        let word = args.trim().to_lowercase();
        let count = match word.as_str() {
            "off" => Some(0),
            _ => word.parse::<u8>().ok().filter(|count| usize::from(*count) <= most),
        };
        let Some(count) = count else {
            let said = t_with("drift.slash.busy.invalid", &[("max", &most.to_string())]);
            return self.inform(said, cx);
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let set = client.keep_busy(&session, count).await;
            this.update(cx, |this, cx| match set {
                Ok(session) => {
                    this.put_session(&session);
                    let said = match count {
                        0 => t("drift.slash.busy.cleared").to_string(),
                        _ => t_with("drift.slash.busy.set", &[("count", &count.to_string())]),
                    };
                    this.inform(said, cx);
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    fn spawn_thread(&mut self, source: String, instruction: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let spawned = client.spawn(&source, instruction.trim()).await;
            this.update_in(cx, |this, window, cx| match spawned {
                Ok(session) => {
                    this.put_session(&session);
                    if this.open_session(cx).as_deref() == Some(source.as_str()) {
                        this.open(Some(session.id), window, cx);
                    }
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// The model and level a summary is written on: what the composer shows.
    pub fn compaction_choice(&self, session: &str) -> ModelChoice {
        let now = self.choice(Some(session));
        ModelChoice {
            variant: now.sendable_level(&self.providers),
            model: now.model,
        }
    }

    /// `/compact` summarises now on the model and level the composer shows.
    fn compact(&mut self, session: String, cx: &mut Context<Self>) {
        let choice = self.compaction_choice(&session);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.compact(&session, &choice).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    /// A workspace command in the open conversation, or in a new one when none is open.
    pub fn run_workspace_command(&mut self, name: String, args: String, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.open_session(cx);
        let workspace = self.selected_workspace.clone();
        let now = self.choice(open.as_deref());
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let session = match (open, workspace) {
                (Some(open), _) => open,
                (None, Some(workspace)) => {
                    let created = client
                        .create_session(&workspace, now.model.clone(), Some(now.agent.clone()))
                        .await;
                    match created {
                        Ok(session) => {
                            let id = session.id.clone();
                            this.update_in(cx, |this, window, cx| {
                                this.put_session(&session);
                                this.open(Some(session.id), window, cx);
                            })
                            .ok();
                            id
                        }
                        Err(error) => {
                            this.update(cx, |this, cx| this.fail(&error, cx)).ok();
                            return;
                        }
                    }
                }
                (None, None) => return,
            };
            if let Err(error) = client.run_command(&session, &name, &args, now.model).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }
}

/// The menu over the composer: commands, a settled command's choices, or how to call it.
pub fn render(shell: &Shell, menu: &Menu, cx: &mut Context<Shell>) -> AnyElement {
    let at = shell.slash.cursor;
    let rows: Vec<AnyElement> = match &menu.fixed {
        None => menu
            .matches
            .iter()
            .enumerate()
            .map(|(index, command)| {
                let usage = command.usage.clone().filter(|_| !command.engine).map(|usage| {
                    div()
                        .ml_auto()
                        .flex_shrink_0()
                        .font_family(type_::code_font())
                        .text_size(text_px(11.))
                        .text_color(color::ink_faint())
                        .child(usage)
                });
                let (command, args) = (command.clone(), menu.args.clone());
                row(index, at == index, cx)
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.slash_pick(command.clone(), args.clone(), window, cx);
                    }))
                    .child(name(format!("/{}", menu.matches[index].name)))
                    .child(about(menu.matches[index].description.clone()))
                    .children(usage)
                    .into_any_element()
            })
            .collect(),
        Some(fixed) if !menu.presets.is_empty() => menu
            .presets
            .iter()
            .enumerate()
            .map(|(index, preset)| {
                let (command, chosen) = (fixed.clone(), preset.clone());
                row(index, at == index, cx)
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.slash_pick_preset(command.clone(), chosen.clone(), window, cx);
                    }))
                    .child(name(preset.label.clone()).max_w(px(140.)).truncate())
                    .child(about(preset.description.clone()))
                    .into_any_element()
            })
            .collect(),
        Some(fixed) => vec![
            div()
                .px(px(12.))
                .py(px(8.))
                .truncate()
                .text_size(text_px(12.))
                .text_color(color::ink_faint())
                .child(fixed.usage.clone().unwrap_or_else(|| format!("/{}", fixed.name)))
                .into_any_element(),
        ],
    };

    let panel = div()
        .w(px(if slim() { 340. } else { 560. }))
        .rounded(corner_px(10.))
        .border_1()
        .border_color(color::edge_strong())
        .bg(color::overlay())
        .shadow_lg()
        .overflow_hidden()
        .child(
            div()
                .id("slash-list")
                .max_h(px(320.))
                .overflow_y_scroll()
                .track_scroll(&shell.slash.list)
                .py(px(4.))
                .children(rows),
        );
    motion::rise_in(panel, "slash-menu", motion::POP).into_any_element()
}

fn row(index: usize, at_cursor: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    div()
        .id(("slash-row", index))
        .flex()
        .items_baseline()
        .gap(px(10.))
        .mx(px(4.))
        .px(px(9.))
        .py(px(6.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .when(at_cursor, |row| row.bg(color::selected()))
        .on_mouse_move(cx.listener(move |shell, _, _, cx| {
            if shell.slash.cursor != index {
                shell.slash.cursor = index;
                cx.notify();
            }
        }))
}

fn name(text: String) -> Div {
    div()
        .flex_shrink_0()
        .font_family(type_::code_font())
        .text_size(text_px(12.))
        .text_color(color::accent())
        .child(text)
}

fn about(text: String) -> Stateful<Div> {
    div()
        .min_w_0()
        .truncate()
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .cut(text)
}

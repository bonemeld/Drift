//! Prompts: the text each model family starts with, and every agent with its prompt, model, tools and rules.

mod create;
mod draft;
mod editor;

use std::collections::HashMap;
use std::future::Future;

use drift_types::api::{BasePrompt, ToolName};
use drift_types::config::agent::{Agent, AgentKind, AgentSource, DisabledAgent, NewAgent, SavedOverrides};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _,
};

use super::Settings;
use crate::app::Shell;
use crate::design::{Cut as _, color, control, corner_px, px, text_px};
use crate::engine::{Client, Error};
use crate::i18n::{find, t};
use crate::tools::agent_label;
use draft::Draft;

/// What the page on the right edits.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Base(String),
    Agent(String),
    Disabled(String),
    New,
}

pub struct Prompts {
    base: Vec<BasePrompt>,
    agents: Vec<Agent>,
    disabled: Vec<DisabledAgent>,
    overrides: SavedOverrides,
    tools: Vec<ToolName>,
    selected: Item,
    /// Base prompts as edited, by id.
    texts: HashMap<String, String>,
    /// Agents as edited, by name.
    drafts: HashMap<String, Draft>,
    new: NewAgent,
    /// Deleting or turning off the shown agent was asked for once.
    sure: bool,
    busy: bool,
    /// Counts what was read, so text boxes start again from it.
    read: u64,
}

impl Default for Prompts {
    fn default() -> Self {
        Self {
            base: Vec::new(),
            agents: Vec::new(),
            disabled: Vec::new(),
            overrides: SavedOverrides::default(),
            tools: Vec::new(),
            selected: Item::Base("all".into()),
            texts: HashMap::new(),
            drafts: HashMap::new(),
            new: blank(),
            sure: false,
            busy: false,
            read: 0,
        }
    }
}

fn blank() -> NewAgent {
    NewAgent {
        name: String::new(),
        description: String::new(),
        kind: AgentKind::All,
        prompt: String::new(),
    }
}

struct Read {
    base: Vec<BasePrompt>,
    agents: Vec<Agent>,
    disabled: Vec<DisabledAgent>,
    overrides: SavedOverrides,
    tools: Vec<ToolName>,
}

/// Agents belong to a workspace, whose files may define some; without one only base prompts are shown.
async fn read(client: &Client, workspace: Option<&str>) -> Result<Read, Error> {
    let config = match workspace {
        Some(id) => Some(client.workspace_config(id).await?),
        None => None,
    };
    let (agents, disabled) = config.map_or_else(Default::default, |config| (config.agents, config.disabled_agents));
    Ok(Read {
        base: client.base_prompts().await?.prompts,
        agents,
        disabled,
        overrides: client.agent_overrides().await?,
        tools: client.tool_names(workspace).await?,
    })
}

impl Prompts {
    pub fn page(&self) -> String {
        format!("{:?}", self.selected)
    }

    fn agent(&self, name: &str) -> Option<&Agent> {
        self.agents.iter().find(|agent| agent.name == name)
    }

    fn prompt(&self, id: &str) -> Option<&BasePrompt> {
        self.base.iter().find(|prompt| prompt.id == id)
    }

    /// The agent as edited, or as it is.
    fn draft(&self, agent: &Agent) -> Draft {
        self.drafts
            .get(&agent.name)
            .cloned()
            .unwrap_or_else(|| Draft::of(agent))
    }

    fn unsaved(&self, item: &Item) -> bool {
        match item {
            Item::Base(id) => {
                let held = self.prompt(id).map(shown);
                self.texts.get(id).is_some_and(|text| Some(text.as_str()) != held)
            }
            Item::Agent(name) => {
                let agent = self.agent(name);
                agent.is_some_and(|agent| self.drafts.get(name).is_some_and(|draft| draft.differs(agent)))
            }
            Item::Disabled(_) | Item::New => false,
        }
    }

    fn customized(&self, item: &Item) -> bool {
        match item {
            Item::Base(id) => self.prompt(id).is_some_and(|prompt| prompt.custom.is_some()),
            Item::Agent(name) => self.overrides.contains_key(name),
            Item::Disabled(_) | Item::New => false,
        }
    }

    fn forget(&mut self, item: &Item) {
        match item {
            Item::Base(id) => drop(self.texts.remove(id)),
            Item::Agent(name) | Item::Disabled(name) => drop(self.drafts.remove(name)),
            Item::New => self.new = blank(),
        }
        self.read += 1;
    }

    fn take(&mut self, read: Read) {
        self.base = read.base;
        self.agents = read.agents;
        self.disabled = read.disabled;
        self.overrides = read.overrides;
        self.tools = read.tools;
        self.read += 1;
        let there = match &self.selected {
            Item::Agent(name) => self.agent(name).is_some(),
            Item::Disabled(name) => self.disabled.iter().any(|agent| agent.name == *name),
            Item::Base(_) | Item::New => true,
        };
        if !there {
            self.selected = Item::Base("all".into());
        }
    }
}

impl Settings {
    fn took_prompts(&mut self, read: Result<Read, Error>, then: Option<(Item, bool)>) {
        self.prompts.busy = false;
        let read = match read {
            Ok(read) => read,
            Err(error) => return self.error = Some(error.to_string()),
        };
        if let Some((item, said)) = then {
            let edited = std::mem::replace(&mut self.prompts.selected, item);
            self.prompts.forget(&edited);
            self.notice = said.then(|| t("drift.settings.prompts.saved").into());
        }
        self.prompts.take(read);
    }
}

/// A base prompt's text in use: the user's, else Drift's.
fn shown(prompt: &BasePrompt) -> &str {
    prompt.custom.as_deref().unwrap_or(&prompt.default)
}

impl Shell {
    pub fn read_prompts(&mut self, cx: &mut Context<Self>) {
        self.act_on_prompts(async { Ok(()) }, None, cx);
    }

    /// Does one thing, then reads the page again; done, the shown item is no longer edited and `then` is shown.
    fn act_on_prompts(
        &mut self,
        act: impl Future<Output = Result<(), Error>> + 'static,
        then: Option<(Item, bool)>,
        cx: &mut Context<Self>,
    ) {
        let (client, workspace) = (self.client.clone(), self.selected_workspace.clone());
        let Some(settings) = self.settings() else { return };
        settings.prompts.busy = true;
        settings.prompts.sure = false;
        settings.error = None;
        settings.notice = None;
        cx.spawn(async move |this, cx| {
            let done = async {
                act.await?;
                read(&client, workspace.as_deref()).await
            };
            let done = done.await;
            this.update(cx, |this, cx| {
                if then.is_some() {
                    this.read_agents(cx);
                }
                if let Some(settings) = this.settings() {
                    settings.took_prompts(done, then);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn edit_prompts(&mut self, edit: impl FnOnce(&mut Prompts), cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.notice = None;
            edit(&mut settings.prompts);
        }
        cx.notify();
    }

    fn edit_agent(&mut self, name: &str, edit: impl FnOnce(&mut Draft), cx: &mut Context<Self>) {
        self.edit_prompts(
            |prompts| {
                let Some(agent) = prompts.agent(name) else { return };
                let mut draft = prompts.draft(agent);
                edit(&mut draft);
                prompts.drafts.insert(name.to_string(), draft);
            },
            cx,
        );
    }

    fn save_prompt(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        let prompts = &settings.prompts;
        let item = prompts.selected.clone();
        let then = Some((item.clone(), true));
        match item {
            Item::Base(id) => {
                let Some(text) = prompts.texts.get(&id).cloned() else {
                    return;
                };
                let save = async move { client.save_base_prompt(&id, text).await.map(drop) };
                self.act_on_prompts(save, then, cx);
            }
            Item::Agent(name) => {
                let Some(agent) = prompts.agent(&name) else { return };
                let changes = prompts.draft(agent).changes(agent, prompts.overrides.get(&name));
                let save = async move { client.save_agent_override(&name, &changes).await.map(drop) };
                self.act_on_prompts(save, then, cx);
            }
            Item::Disabled(_) | Item::New => {}
        }
    }

    /// Drops what was typed, and what was saved over Drift's own.
    fn reset_prompt(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        let item = settings.prompts.selected.clone();
        if !settings.prompts.customized(&item) {
            settings.prompts.forget(&item);
            return cx.notify();
        }
        let then = Some((item.clone(), false));
        let reset = async move {
            match item {
                Item::Base(id) => client.reset_base_prompt(&id).await.map(drop),
                Item::Agent(name) => client.reset_agent_override(&name).await.map(drop),
                Item::Disabled(_) | Item::New => Ok(()),
            }
        };
        self.act_on_prompts(reset, then, cx);
    }

    /// Deletes the user's own agent, or turns off one of Drift's or a bundle's; the first press only asks.
    fn drop_agent(&mut self, name: String, own: bool, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        if !std::mem::replace(&mut settings.prompts.sure, true) {
            return cx.notify();
        }
        let changed = settings.prompts.overrides.contains_key(&name);
        let then = match own {
            true => Item::Agent(name.clone()),
            false => Item::Disabled(name.clone()),
        };
        let remove = async move {
            if !own {
                return client.disable_agent(&name).await;
            }
            client.delete_agent_file(&name).await?;
            // Changes to an agent go with it.
            match changed {
                true => client.reset_agent_override(&name).await.map(drop),
                false => Ok(()),
            }
        };
        self.act_on_prompts(remove, Some((then, false)), cx);
    }

    fn enable_agent(&mut self, name: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let then = Item::Agent(name.clone());
        let enable = async move { client.delete_agent_file(&name).await };
        self.act_on_prompts(enable, Some((then, false)), cx);
    }

    fn create_agent(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        let agent = settings.prompts.new.clone();
        let then = Item::Agent(agent.name.clone());
        let create = async move { client.create_agent(&agent).await };
        self.act_on_prompts(create, Some((then, false)), cx);
    }
}

fn family(id: &str) -> String {
    let said = find(&format!("drift.settings.prompts.family.{id}"));
    said.map_or_else(|| id.to_string(), str::to_string)
}

/// The agents a conversation can run as, those only handed tasks, and Drift's own jobs.
fn groups(agents: &[Agent]) -> [(&'static str, Vec<&Agent>); 3] {
    let mut named: Vec<&Agent> = agents.iter().collect();
    named.sort_by(|a, b| a.name.cmp(&b.name));
    let of = |wanted: fn(&Agent) -> bool| named.iter().copied().filter(|agent| wanted(agent)).collect::<Vec<_>>();
    [
        (
            "settings.agents.title",
            of(|agent| !agent.hidden && matches!(agent.kind, AgentKind::Primary | AgentKind::All)),
        ),
        (
            "drift.settings.prompts.group.subagents",
            of(|agent| !agent.hidden && agent.kind == AgentKind::Subagent),
        ),
        (
            "drift.settings.prompts.group.background",
            of(|agent| agent.hidden || agent.kind == AgentKind::Action),
        ),
    ]
}

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let prompts = &settings.prompts;
    let body = match &prompts.selected {
        Item::Base(id) => prompts
            .prompt(id)
            .map(|prompt| editor::base(prompts, prompt, window, cx)),
        Item::Agent(name) => prompts
            .agent(name)
            .map(|agent| editor::agent(shell, prompts, agent, window, cx)),
        Item::Disabled(name) => {
            let agent = prompts.disabled.iter().find(|agent| agent.name == *name);
            agent.map(|agent| editor::disabled(prompts, agent, cx))
        }
        Item::New => Some(create::render(prompts, window, cx)),
    };
    div()
        .flex()
        .gap(px(24.))
        .child(nav(prompts, cx))
        .child(div().flex_1().min_w_0().children(body))
        .into_any_element()
}

fn nav(prompts: &Prompts, cx: &mut Context<Shell>) -> AnyElement {
    let base = prompts
        .base
        .iter()
        .map(|prompt| (Item::Base(prompt.id.clone()), family(&prompt.id)));
    let mut lists = vec![("drift.settings.prompts.group.base", base.collect::<Vec<_>>())];
    for (title, agents) in groups(&prompts.agents) {
        let agents = agents.into_iter();
        lists.push((
            title,
            agents
                .map(|agent| (Item::Agent(agent.name.clone()), agent_label(&agent.name)))
                .collect(),
        ));
    }
    let off = prompts.disabled.iter();
    let off = off.map(|agent| (Item::Disabled(agent.name.clone()), agent_label(&agent.name)));
    lists.push(("drift.settings.agents.disabledGroup", off.collect()));
    lists.push(("", vec![(Item::New, t("drift.settings.agents.new").to_string())]));
    let lists: Vec<AnyElement> = lists
        .into_iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(title, items)| {
            let items: Vec<AnyElement> = items.into_iter().map(|item| nav_item(prompts, item, cx)).collect();
            let heading = (!title.is_empty()).then(|| {
                div()
                    .px(px(8.))
                    .pb(px(6.))
                    .text_size(text_px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color::ink_faint())
                    .child(t(title))
            });
            div().children(heading).children(items).into_any_element()
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(16.))
        .w(px(168.))
        .children(lists)
        .into_any_element()
}

/// A nav entry, marked when it has unsaved edits, a problem, or changes over Drift's own.
fn nav_item(prompts: &Prompts, (item, label): (Item, String), cx: &mut Context<Shell>) -> AnyElement {
    let on = prompts.selected == item;
    let broken = matches!(&item, Item::Agent(name) if prompts.agent(name).is_some_and(|agent| agent.problem.is_some()));
    let dot = |ink| {
        div()
            .id("prompt-mark")
            .flex_shrink_0()
            .size(px(6.))
            .rounded_full()
            .bg(ink)
    };
    let mark = match () {
        () if prompts.unsaved(&item) => Some(control::hinted(
            div()
                .id("prompt-unsaved")
                .flex_shrink_0()
                .text_size(text_px(11.))
                .text_color(color::warn())
                .child(t("drift.settings.prompts.unsavedShort")),
            t("drift.settings.prompts.unsaved"),
        )),
        () if broken => Some(dot(color::danger())),
        () if prompts.customized(&item) => Some(control::hinted(
            dot(color::accent()),
            t("drift.settings.prompts.customized"),
        )),
        () => None,
    };
    div()
        .id(SharedString::from(format!("prompts-{item:?}")))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .py(px(5.))
        .rounded(corner_px(6.))
        .text_size(text_px(13.))
        .cursor_pointer()
        .text_color(if on { color::ink() } else { color::ink_muted() })
        .when(on, |entry| entry.bg(color::selected()))
        .when(!on, |entry| {
            entry.hover(|entry| entry.bg(color::hover()).text_color(color::ink()))
        })
        .on_click(cx.listener(move |shell, _, _, cx| {
            if let Some(settings) = shell.settings() {
                settings.error = None;
            }
            shell.edit_prompts(
                |prompts| {
                    prompts.selected = item.clone();
                    prompts.sure = false;
                },
                cx,
            );
        }))
        .child(div().flex_1().min_w_0().truncate().cut(label))
        .children(mark)
        .into_any_element()
}

/// Whether the user's file defines it, so it can be deleted; else whether it can be turned off instead.
fn removal(agent: &Agent) -> Option<bool> {
    match agent.source {
        AgentSource::User => Some(true),
        AgentSource::Builtin | AgentSource::Bundle if agent.kind != AgentKind::Action => Some(false),
        AgentSource::Builtin | AgentSource::Bundle | AgentSource::Workspace => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn agent(name: &str, more: serde_json::Value) -> Agent {
        let mut agent = json!({ "name": name, "description": "" });
        agent
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().cloned().unwrap());
        serde_json::from_value(agent).unwrap()
    }

    #[test]
    fn agents_are_grouped_by_who_runs_them() {
        let agents = [
            agent("title", json!({ "kind": "action" })),
            agent("plan", json!({})),
            agent("explore", json!({ "kind": "subagent" })),
            agent("build", json!({ "kind": "all" })),
            agent("quiet", json!({ "hidden": true })),
        ];
        let names = groups(&agents).map(|(_, held)| held.iter().map(|agent| agent.name.as_str()).collect::<Vec<_>>());
        assert_eq!(names, [vec!["build", "plan"], vec!["explore"], vec!["quiet", "title"]]);
    }

    #[test]
    fn the_users_agents_are_deleted_and_drifts_turned_off_but_not_its_jobs() {
        assert_eq!(removal(&agent("mine", json!({ "source": "user" }))), Some(true));
        assert_eq!(removal(&agent("plan", json!({}))), Some(false));
        assert_eq!(removal(&agent("title", json!({ "kind": "action" }))), None);
        assert_eq!(removal(&agent("theirs", json!({ "source": "workspace" }))), None);
    }
}

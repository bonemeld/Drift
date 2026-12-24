//! The page beside the list: a base prompt's text, an agent and everything Settings changes on it, or one that is off.

use std::rc::Rc;

use drift_types::api::BasePrompt;
use drift_types::config::agent::{Agent, AgentKind, AgentSource, DisabledAgent};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::draft::{Draft, Offered};
use super::{Prompts, family, removal, shown};
use crate::app::Shell;
use crate::choice;
use crate::design::control::{self, Tone};
use crate::design::{color, corner_px, px, text_px, type_};
use crate::i18n::{find, t, t_with};
use crate::settings::rows::{self, Dropdown};
use crate::settings::{fields, rules};

/// A dropdown's key for a choice left to the conversation or the model.
const INHERIT: &str = "inherit";
/// How tall a prompt's box is, in lines, and how tall it grows.
const LINES: (usize, usize) = (14, 28);

/// An item's name and what it is, with its buttons on the right.
pub fn heading(title: String, about: String, buttons: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(text_px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(text_px(12.))
                        .text_color(color::ink_faint())
                        .child(about),
                ),
        )
        .children(buttons)
        .into_any_element()
}

pub fn page(parts: Vec<AnyElement>) -> AnyElement {
    div().flex().flex_col().gap(px(20.)).children(parts).into_any_element()
}

/// A titled prompt box handing on every change.
pub fn prompt_box(
    title: &'static str,
    id: String,
    (given, placeholder): (&str, &'static str),
    (save, window): (fields::Save, &mut Window),
    cx: &mut Context<Shell>,
) -> AnyElement {
    let text = fields::area(id, (given, placeholder, LINES), save, window, cx);
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(rows::heading(t(title)))
        .child(text)
        .into_any_element()
}

/// Reset, when there is something to go back from, and Save.
fn saving(prompts: &Prompts, usable: bool, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let item = &prompts.selected;
    let unsaved = prompts.unsaved(item);
    let mut buttons = Vec::new();
    if unsaved || prompts.customized(item) {
        let reset = rows::button("prompt-reset", t("common.reset"));
        let reset = match prompts.busy {
            true => control::disabled(reset),
            false => reset.on_click(cx.listener(|shell, _, _, cx| shell.reset_prompt(cx))),
        };
        buttons.push(reset.into_any_element());
    }
    let save = control::button("prompt-save", t("common.save"), Tone::Solid).py(px(4.));
    let save = match unsaved && usable && !prompts.busy {
        true => save.on_click(cx.listener(|shell, _, _, cx| shell.save_prompt(cx))),
        false => control::disabled(save),
    };
    buttons.push(save.into_any_element());
    buttons
}

pub fn base(prompts: &Prompts, prompt: &BasePrompt, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let all = prompt.id == "all";
    let (about, placeholder) = match all {
        true => (
            "drift.settings.prompts.allDescription",
            t("drift.settings.prompts.allPlaceholder"),
        ),
        false => ("drift.settings.prompts.familyDescription", ""),
    };
    let text = prompts
        .texts
        .get(&prompt.id)
        .map_or_else(|| shown(prompt), String::as_str);
    let id = prompt.id.clone();
    let save: fields::Save = Rc::new(move |shell, text, cx| {
        shell.edit_prompts(|prompts| drop(prompts.texts.insert(id.clone(), text)), cx);
    });
    let buttons = saving(prompts, !text.trim().is_empty(), cx);
    let area = format!("prompt-base-{}-{}", prompt.id, prompts.read);
    page(vec![
        heading(family(&prompt.id), t(about).to_string(), buttons),
        prompt_box(
            "drift.settings.prompts.systemPrompt",
            area,
            (text, placeholder),
            (save, window),
            cx,
        ),
    ])
}

/// Where an agent's definition is, unless it is Drift's own.
fn defined(agent: &Agent) -> Option<String> {
    let key = match agent.source {
        AgentSource::Builtin => return None,
        AgentSource::Bundle => "drift.settings.agents.source.bundle",
        AgentSource::User => "drift.settings.agents.source.user",
        AgentSource::Workspace => "drift.settings.agents.source.workspace",
    };
    Some(t_with(key, &[("name", &agent.name)]))
}

fn remove_button(prompts: &Prompts, agent: &Agent, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let own = removal(agent)?;
    let label = match (own, prompts.sure) {
        (true, false) => "drift.settings.agents.delete",
        (true, true) => "drift.settings.agents.confirmDelete",
        (false, false) => "drift.settings.agents.disable",
        (false, true) => "drift.settings.agents.confirmDisable",
    };
    let button = match own || prompts.sure {
        true => control::button("agent-remove", t(label), Tone::Danger),
        false => rows::button("agent-remove", t(label)),
    };
    let name = agent.name.clone();
    let button = match prompts.busy {
        true => control::disabled(button),
        false => button.on_click(cx.listener(move |shell, _, _, cx| shell.drop_agent(name.clone(), own, cx))),
    };
    Some(button.into_any_element())
}

pub fn agent(
    shell: &Shell,
    prompts: &Prompts,
    agent: &Agent,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let draft = prompts.draft(agent);
    let mut buttons: Vec<AnyElement> = remove_button(prompts, agent, cx).into_iter().collect();
    buttons.extend(saving(prompts, !draft.lacks_tools(), cx));
    let mut parts = vec![heading(
        crate::tools::agent_label(&agent.name),
        agent.description.clone(),
        buttons,
    )];
    parts.extend(defined(agent).map(|place| {
        div()
            .font_family(type_::code_font())
            .text_size(text_px(11.5))
            .text_color(color::ink_faint())
            .child(place)
            .into_any_element()
    }));
    parts.extend(agent.problem.clone().map(|problem| {
        div()
            .rounded(corner_px(6.))
            .border_1()
            .border_color(color::danger().opacity(0.4))
            .bg(color::danger().opacity(0.1))
            .px(px(12.))
            .py(px(8.))
            .text_size(text_px(12.))
            .text_color(color::danger())
            .child(problem)
            .into_any_element()
    }));
    parts.push(behavior(shell, agent, &draft, cx));
    let name = agent.name.clone();
    let save: fields::Save = Rc::new(move |shell, text, cx| shell.edit_agent(&name, |draft| draft.prompt = text, cx));
    parts.push(prompt_box(
        "drift.settings.prompts.agentPrompt",
        format!("prompt-agent-{}-{}", agent.name, prompts.read),
        (&draft.prompt, t("drift.settings.prompts.inheritsFamily")),
        (save, window),
        cx,
    ));
    // Drift's own jobs only answer in text, so they have no tools or rules.
    if agent.kind != AgentKind::Action {
        parts.extend(tools(prompts, agent, &draft, cx));
        let name = agent.name.clone();
        let edit: rules::Edit =
            Rc::new(move |shell, change, cx| shell.edit_agent(&name, |draft| change(&mut draft.rules), cx));
        let lines = rules::lines(&format!("agent-rule-{}", agent.name), &draft.rules, &edit, window, cx);
        parts.push(rows::group(t("drift.settings.permissions"), lines));
    }
    page(parts)
}

type Options = Vec<(SharedString, SharedString)>;

/// The models shown in the composer's picker under their providers, with `now` even when it is not one.
fn models(shell: &Shell, agent: &Agent, now: &str) -> Options {
    let inherited = match agent.name.as_str() {
        "title" => "drift.settings.agents.automaticSmallModel",
        "compaction" => "drift.settings.agents.currentSessionModel",
        _ => "drift.settings.agents.currentModel",
    };
    let mut options: Options = vec![(INHERIT.into(), t(inherited).into())];
    let mut under = None;
    for item in choice::model_items(&shell.providers, &shell.prefs) {
        if item.group != under {
            under.clone_from(&item.group);
            options.push((SharedString::default(), item.group.unwrap_or_default().into()));
        }
        options.push((item.id.into(), item.label.into()));
    }
    if !now.is_empty() && options.iter().all(|(id, _)| id != now) {
        options.push((now.to_string().into(), now.to_string().into()));
    }
    options
}

/// The levels the chosen model has, or with none chosen every connected model's, with `now` even when it is not one.
fn levels(shell: &Shell, draft: &Draft) -> Options {
    let pinned = choice::model_ref(&draft.model).and_then(|model| choice::find(&shell.providers, &model));
    let connected = shell.providers.iter().filter(|provider| provider.connected);
    let models: Vec<_> = match pinned {
        Some(model) => vec![model],
        None => connected.flat_map(|provider| provider.models.values()).collect(),
    };
    let mut names: Vec<&str> = Vec::new();
    let offered = models.iter().flat_map(|model| &model.variants);
    for name in offered
        .map(|variant| variant.name.as_str())
        .chain([draft.variant.as_str()])
    {
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names.sort_by_key(|name| {
        let at = ORDER.iter().position(|known| known == name);
        (at.unwrap_or(ORDER.len()), *name)
    });
    let first = (INHERIT.into(), t("drift.settings.prompts.variantPlaceholder").into());
    let named = names
        .into_iter()
        .map(|name| (name.to_string().into(), choice::level_label(name).into()));
    [first].into_iter().chain(named).collect()
}

const ORDER: [&str; 10] = [
    "none",
    "thinking",
    "minimal",
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
    "ultra",
    "persistent",
];

/// A dropdown whose first choice leaves it to the conversation or the model.
fn picked(
    id: &str,
    (title, about): (&'static str, &'static str),
    (options, now): (Options, &str),
    pick: fn(&mut Draft, String),
    (agent, cx): (&Agent, &mut Context<Shell>),
) -> AnyElement {
    let selected = if now.is_empty() { INHERIT } else { now };
    let name = agent.name.clone();
    let control = rows::dropdown(
        &format!("{id}-{}", agent.name),
        Dropdown::one(options, selected.to_string()),
        Rc::new(move |shell, key, cx| {
            let key = if key == INHERIT { "" } else { key };
            shell.edit_agent(&name, |draft| pick(draft, key.to_string()), cx);
        }),
        cx,
    );
    rows::row(format!("{id}-row"), t(title), t(about))
        .child(control)
        .into_any_element()
}

fn behavior(shell: &Shell, agent: &Agent, draft: &Draft, cx: &mut Context<Shell>) -> AnyElement {
    let mut lines = Vec::new();
    // A conversation's agent runs on the conversation's model.
    if agent.kind != AgentKind::Primary {
        lines.push(picked(
            "agent-model",
            ("command.category.model", "drift.settings.prompts.modelDescription"),
            (models(shell, agent, &draft.model), &draft.model),
            |draft, model| draft.model = model,
            (agent, cx),
        ));
    }
    if agent.kind != AgentKind::Action {
        lines.push(picked(
            "agent-level",
            (
                "drift.settings.prompts.variant",
                "drift.settings.prompts.variantDescription",
            ),
            (levels(shell, draft), &draft.variant),
            |draft, variant| draft.variant = variant,
            (agent, cx),
        ));
    }
    rows::group(t("drift.settings.prompts.behaviorGroup"), lines)
}

fn tools(prompts: &Prompts, agent: &Agent, draft: &Draft, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let options = [
        ("all", "drift.settings.prompts.tools.all"),
        ("only", "drift.settings.prompts.tools.only"),
        ("except", "drift.settings.prompts.tools.except"),
    ];
    let now = match draft.offered {
        Offered::All => "all",
        Offered::Only => "only",
        Offered::Except => "except",
    };
    let mode = picked(
        "agent-tools",
        (
            "drift.settings.prompts.toolsOffered",
            "drift.settings.prompts.toolsDescription",
        ),
        (options.map(|(key, label)| (key.into(), t(label).into())).to_vec(), now),
        |draft, key| {
            draft.offered = match key.as_str() {
                "only" => Offered::Only,
                "except" => Offered::Except,
                _ => Offered::All,
            };
            if draft.offered == Offered::All {
                draft.tools.clear();
            }
        },
        (agent, cx),
    );
    let title = t("drift.settings.prompts.tools");
    if draft.offered == Offered::All {
        return vec![rows::group(title, [mode])];
    }
    let built_in = prompts.tools.iter().filter(|tool| tool.server.is_none());
    let mut names: Vec<&String> = built_in.map(|tool| &tool.name).collect();
    // One the engine no longer offers stays, so it can be taken out.
    let known = |name: &String| prompts.tools.iter().any(|tool| tool.name.eq_ignore_ascii_case(name));
    names.extend(draft.tools.iter().filter(|name| !known(name)));
    let switches = names
        .into_iter()
        .map(|name| tool_row(agent, draft, (name, vec![name.clone()]), cx))
        .collect();
    let mut lines = vec![mode, columns(switches)];
    if draft.lacks_tools() {
        let warning = t("drift.settings.prompts.tools.none");
        lines.push(
            div()
                .py(px(10.))
                .text_size(text_px(12.))
                .text_color(color::warn())
                .child(warning)
                .into_any_element(),
        );
    }
    let mut parts = vec![rows::group(title, lines)];
    let mut servers: Vec<&String> = prompts.tools.iter().filter_map(|tool| tool.server.as_ref()).collect();
    servers.sort();
    servers.dedup();
    let servers: Vec<AnyElement> = servers
        .into_iter()
        .map(|server| {
            let tools = prompts.tools.iter().filter(|tool| tool.server.as_ref() == Some(server));
            tool_row(
                agent,
                draft,
                (server, tools.map(|tool| tool.name.clone()).collect()),
                cx,
            )
        })
        .collect();
    if !servers.is_empty() {
        parts.push(rows::group(t("drift.settings.prompts.mcpTools"), [columns(servers)]));
    }
    parts
}

fn columns(rows: Vec<AnyElement>) -> AnyElement {
    div()
        .grid()
        .grid_cols(2)
        .gap_x(px(24.))
        .children(rows)
        .into_any_element()
}

/// One switch for `tools`: a tool of its own, or everything a server has, which says how many are chosen.
fn tool_row(agent: &Agent, draft: &Draft, (label, tools): (&str, Vec<String>), cx: &mut Context<Shell>) -> AnyElement {
    let on = tools.iter().filter(|tool| draft.has(tool)).count();
    let all = on == tools.len();
    let count = (tools.len() > 1).then(|| match on == 0 || all {
        true => tools.len().to_string(),
        false => format!("{on} / {}", tools.len()),
    });
    let name = agent.name.clone();
    div()
        .id(SharedString::from(format!("tool-{}-{label}", agent.name)))
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(38.))
        .px(px(rows::EDGE))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .cursor_pointer()
        .hover(|row| row.bg(color::hover()))
        .text_size(text_px(12.5))
        .on_click(cx.listener(move |shell, _, _, cx| shell.edit_agent(&name, |draft| draft.toggle(&tools), cx)))
        .child(div().flex_1().min_w_0().truncate().child(label.to_string()))
        .children(count.map(|count| {
            div()
                .text_size(text_px(11.5))
                .text_color(color::ink_faint())
                .child(count)
        }))
        .child(control::toggle(format!("tool-switch-{}-{label}", agent.name), all))
        .into_any_element()
}

/// An agent a file turned off; the user's own file is deleted to turn it on, another's is not touched.
pub fn disabled(prompts: &Prompts, agent: &DisabledAgent, cx: &mut Context<Shell>) -> AnyElement {
    let source = match agent.source {
        AgentSource::User => "user",
        AgentSource::Workspace => "workspace",
        AgentSource::Bundle | AgentSource::Builtin => "bundle",
    };
    let about = find(&format!("drift.settings.agents.disabledBy.{source}")).unwrap_or_default();
    let about = about.replace("{{name}}", &agent.name);
    let name = agent.name.clone();
    let enable = (agent.source == AgentSource::User).then(|| {
        let button = control::button("agent-enable", t("drift.settings.agents.enable"), Tone::Solid).py(px(4.));
        match prompts.busy {
            true => control::disabled(button),
            false => button.on_click(cx.listener(move |shell, _, _, cx| shell.enable_agent(name.clone(), cx))),
        }
        .into_any_element()
    });
    heading(
        crate::tools::agent_label(&agent.name),
        about,
        enable.into_iter().collect(),
    )
}

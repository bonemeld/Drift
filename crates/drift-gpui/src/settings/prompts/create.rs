//! The form that writes a new agent's file; its model, tools and rules are set once it exists.

use std::rc::Rc;

use drift_types::config::agent::AgentKind;
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
    div,
};

use super::Prompts;
use super::editor::{heading, page, prompt_box};
use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, px, text_px};
use crate::i18n::{t, t_with};
use crate::settings::fields::{self, Look};
use crate::settings::rows::{self, Dropdown};

const LONGEST: usize = 64;

/// Whether the engine takes `name`: lowercase letters, digits, dashes and underscores, starting with one of the first two.
fn valid(name: &str) -> bool {
    let plain = |ch: char| ch.is_ascii_lowercase() || ch.is_ascii_digit();
    name.len() <= LONGEST && name.starts_with(plain) && name.chars().all(|ch| plain(ch) || ch == '-' || ch == '_')
}

fn problem(prompts: &Prompts) -> Option<String> {
    let name = &prompts.new.name;
    if name.is_empty() {
        return None;
    }
    if !valid(name) {
        return Some(t("drift.settings.agents.nameInvalid").into());
    }
    let taken = prompts.agent(name).is_some() || prompts.disabled.iter().any(|agent| agent.name == *name);
    taken.then(|| t_with("drift.settings.agents.nameTaken", &[("name", name)]))
}

const KINDS: [(&str, AgentKind, &str); 3] = [
    ("all", AgentKind::All, "drift.settings.agents.kind.all"),
    ("primary", AgentKind::Primary, "drift.settings.agents.kind.primary"),
    ("subagent", AgentKind::Subagent, "drift.settings.agents.kind.subagent"),
];

pub fn render(prompts: &Prompts, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let new = &prompts.new;
    let problem = problem(prompts);
    let create = control::button("agent-create", t("drift.settings.agents.create"), Tone::Solid).py(px(4.));
    let create = match new.name.is_empty() || problem.is_some() || prompts.busy {
        true => control::disabled(create),
        false => create.on_click(cx.listener(|shell, _, _, cx| shell.create_agent(cx))),
    };
    let look = |placeholder: &'static str, code: bool| Look {
        width: Some(208.),
        placeholder: placeholder.into(),
        code,
        live: true,
        ..Look::default()
    };
    let name = fields::saved(
        "agent-name",
        (&new.name, look("reviewer", true)),
        Rc::new(|shell, text, cx| shell.edit_prompts(|prompts| prompts.new.name = text.trim().to_string(), cx)),
        window,
        cx,
    );
    let about = fields::saved(
        "agent-about",
        (&new.description, look("", false)),
        Rc::new(|shell, text, cx| shell.edit_prompts(|prompts| prompts.new.description = text, cx)),
        window,
        cx,
    );
    let now = KINDS
        .iter()
        .find(|(_, kind, _)| *kind == new.kind)
        .map_or("all", |(key, ..)| key);
    let kind = rows::dropdown(
        "agent-kind",
        Dropdown::one(KINDS.map(|(key, _, label)| (key.into(), t(label).into())).to_vec(), now),
        Rc::new(|shell, key, cx| {
            let kind = KINDS.iter().find(|(known, ..)| *known == key).map(|(_, kind, _)| *kind);
            shell.edit_prompts(|prompts| prompts.new.kind = kind.unwrap_or(AgentKind::All), cx);
        }),
        cx,
    );
    let row = |id: &'static str, title: &'static str, hint: &'static str, control: AnyElement| {
        rows::row(id, t(title), t(hint)).child(control).into_any_element()
    };
    let identity = rows::group(
        t("drift.settings.agents.identity"),
        [
            row(
                "agent-name-row",
                "drift.settings.agents.name",
                "drift.settings.agents.nameHint",
                name,
            ),
            row(
                "agent-about-row",
                "drift.settings.agents.description",
                "drift.settings.agents.descriptionHint",
                about,
            ),
            row(
                "agent-kind-row",
                "drift.settings.agents.kind",
                "drift.settings.agents.kindHint",
                kind,
            ),
        ],
    );
    let save: fields::Save = Rc::new(|shell, text, cx| shell.edit_prompts(|prompts| prompts.new.prompt = text, cx));
    let prompt = prompt_box(
        "drift.settings.prompts.agentPrompt",
        "agent-new-prompt".into(),
        (&new.prompt, t("drift.settings.agents.promptPlaceholder")),
        (save, window),
        cx,
    );
    let mut parts = vec![heading(
        t("drift.settings.agents.new").into(),
        t("drift.settings.agents.newDescription").into(),
        vec![create.into_any_element()],
    )];
    parts.extend(problem.map(|problem| {
        div()
            .text_size(text_px(12.))
            .text_color(color::danger())
            .child(problem)
            .into_any_element()
    }));
    parts.extend([identity, prompt]);
    page(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_what_the_engine_takes() {
        assert!(valid("reviewer") && valid("2nd_look-1"));
        assert!(["", "Reviewer", "-a", "a b", "é"].iter().all(|name| !valid(name)));
        assert!(!valid(&"a".repeat(65)));
    }
}

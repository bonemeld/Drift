//! Permissions: the rules every workspace follows, in the order they are checked, and what one workspace always
//! allows.

use std::rc::Rc;

use drift_engine::permission::{Decision, Grant, Rule};
use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::fields::{self, Look};
use super::rows::{self, Dropdown};
use super::{Settings, panel};
use crate::app::Shell;
use crate::attention::grant_parts;
use crate::design::control::{self, Tone};
use crate::design::{color, px, text_px, type_};
use crate::i18n::t;

/// The kinds of call tools ask about; `*` matches every one.
const KINDS: [&str; 13] = [
    "*",
    "bash",
    "edit",
    "read",
    "glob",
    "grep",
    "webfetch",
    "websearch",
    "generate_image",
    "mcp",
    "skill",
    "task",
    "project-commands",
];
/// A workspace with this many grants gets a box to filter them.
const FILTER_FROM: usize = 8;

#[derive(Default)]
pub struct Permissions {
    /// The rules as edited, each with a number its text box is kept by.
    rules: Vec<(u64, Rule)>,
    saved: Vec<Rule>,
    numbered: u64,
    /// The workspace whose grants are shown, when not the open one.
    chosen: Option<String>,
    grants: Vec<Grant>,
}

impl Permissions {
    fn take(&mut self, rules: Vec<Rule>) {
        self.saved = rules.clone();
        self.rules.clear();
        for rule in rules {
            self.add(rule);
        }
    }

    fn add(&mut self, rule: Rule) {
        self.numbered += 1;
        self.rules.push((self.numbered, rule));
    }

    fn edited(&self) -> Vec<Rule> {
        self.rules.iter().map(|(_, rule)| rule.clone()).collect()
    }

    fn move_rule(&mut self, at: usize, down: bool) {
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if to < self.rules.len() {
            self.rules.swap(at, to);
        }
    }
}

impl Shell {
    pub fn read_permissions(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.ask(
            async move { client.permission_rules().await },
            |settings, rules| settings.permissions.take(rules),
            cx,
        );
        self.read_grants(cx);
    }

    fn edit_rules(&mut self, edit: impl FnOnce(&mut Permissions), cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.notice = None;
            edit(&mut settings.permissions);
        }
        cx.notify();
    }

    fn save_rules(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = self.settings() else { return };
        let rules = settings.permissions.edited();
        let client = self.client.clone();
        self.ask(
            async move { client.save_permission_rules(&rules).await },
            |settings, rules| {
                settings.permissions.take(rules);
                settings.notice = Some(t("drift.permissions.saved").into());
            },
            cx,
        );
    }

    /// The workspace whose grants are shown: the picked one, else the open one, else the first.
    fn granting_workspace(&self, chosen: Option<&String>) -> Option<String> {
        chosen
            .or(self.selected_workspace.as_ref())
            .filter(|id| self.workspaces.iter().any(|entry| entry.info.id == **id))
            .or(self.workspaces.first().map(|entry| &entry.info.id))
            .cloned()
    }

    fn shown_grants_of(&mut self) -> Option<String> {
        let chosen = self.settings()?.permissions.chosen.clone();
        self.granting_workspace(chosen.as_ref())
    }

    fn read_grants(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.shown_grants_of() else {
            return;
        };
        let client = self.client.clone();
        self.ask(
            async move { client.permission_grants(&workspace).await },
            |settings, grants| settings.permissions.grants = grants,
            cx,
        );
    }

    fn revoke_grant(&mut self, grant: Option<Grant>, cx: &mut Context<Self>) {
        let Some(workspace) = self.shown_grants_of() else {
            return;
        };
        let client = self.client.clone();
        self.ask(
            async move { client.revoke_grant(&workspace, grant.as_ref()).await },
            |settings, grants| settings.permissions.grants = grants,
            cx,
        );
    }
}

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(rules_group(&settings.permissions, window, cx))
        .child(grants_group(shell, &settings.permissions, window, cx))
        .into_any_element()
}

fn rules_group(permissions: &Permissions, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let changed = permissions.edited() != permissions.saved;
    let reset = changed.then(|| {
        rows::button("rules-reset", t("common.reset")).on_click(cx.listener(|shell, _, _, cx| {
            shell.edit_rules(
                |permissions| {
                    let saved = permissions.saved.clone();
                    permissions.take(saved);
                },
                cx,
            );
        }))
    });
    let save = control::button("rules-save", t("common.save"), Tone::Solid)
        .px(px(12.))
        .py(px(4.));
    let save = match changed {
        true => save.on_click(cx.listener(|shell, _, _, cx| shell.save_rules(cx))),
        false => control::disabled(save),
    };
    let actions = div().flex().gap(px(8.)).children(reset).child(save).into_any_element();
    let last = permissions.rules.len().saturating_sub(1);
    let mut lines: Vec<AnyElement> = permissions
        .rules
        .iter()
        .enumerate()
        .map(|(at, (number, rule))| rule_row((at, last), *number, rule, window, cx))
        .collect();
    if lines.is_empty() {
        lines.push(panel::plain(t("drift.permissions.empty")));
    }
    let add = rows::button("rules-add", t("drift.permissions.add")).on_click(cx.listener(|shell, _, _, cx| {
        let rule = Rule {
            kind: "bash".into(),
            pattern: String::new(),
            decision: Decision::Ask,
        };
        shell.edit_rules(|permissions| permissions.add(rule), cx);
    }));
    lines.push(div().flex().px(px(4.)).py(px(10.)).child(add).into_any_element());
    lines.push(panel::plain(t("drift.permissions.rulesDescription")));
    rows::group_with(t("drift.permissions.rules"), Some(actions), lines)
}

fn decision_key(decision: Decision) -> &'static str {
    match decision {
        Decision::Allow => "allow",
        Decision::Ask => "ask",
        Decision::Deny => "deny",
    }
}

/// One rule: its kind, pattern and decision, and buttons that move and remove it.
fn rule_row(
    (at, last): (usize, usize),
    number: u64,
    rule: &Rule,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let mut kinds: Vec<(SharedString, SharedString)> = KINDS
        .iter()
        .map(|kind| match *kind {
            "*" => ("*".into(), t("drift.permissions.kind.all").into()),
            kind => (kind.into(), kind.into()),
        })
        .collect();
    if !KINDS.contains(&rule.kind.as_str()) {
        kinds.push((rule.kind.clone().into(), rule.kind.clone().into()));
    }
    let kind = rows::dropdown(
        &format!("rule-kind-{number}"),
        Dropdown {
            width: 152.,
            ..Dropdown::one(kinds, rule.kind.clone())
        },
        Rc::new(move |shell, key, cx| {
            let kind = key.to_string();
            shell.edit_rules(|permissions| permissions.rules[at].1.kind = kind, cx);
        }),
        cx,
    );
    let decisions = vec![
        ("allow".into(), t("drift.permissions.decision.allow").into()),
        ("ask".into(), t("drift.permissions.decision.ask").into()),
        ("deny".into(), t("drift.permissions.decision.deny").into()),
    ];
    let decision = rows::dropdown(
        &format!("rule-decision-{number}"),
        Dropdown {
            width: 104.,
            ..Dropdown::one(decisions, decision_key(rule.decision))
        },
        Rc::new(move |shell, key, cx| {
            let decision = match key {
                "allow" => Decision::Allow,
                "deny" => Decision::Deny,
                _ => Decision::Ask,
            };
            shell.edit_rules(|permissions| permissions.rules[at].1.decision = decision, cx);
        }),
        cx,
    );
    let look = Look {
        placeholder: "git push*".into(),
        code: true,
        live: true,
        ..Look::default()
    };
    let pattern = fields::saved(
        format!("rule-pattern-{number}"),
        (&rule.pattern, look),
        Rc::new(move |shell, text, cx| {
            shell.edit_rules(
                |permissions| {
                    if let Some((_, rule)) = permissions.rules.iter_mut().find(|(id, _)| *id == number) {
                        rule.pattern = text;
                    }
                },
                cx,
            );
        }),
        window,
        cx,
    );
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(4.))
        .py(px(8.))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .child(kind)
        .child(pattern)
        .child(decision)
        .children(rule_buttons((at, last), number, cx))
        .into_any_element()
}

fn rule_buttons((at, last): (usize, usize), number: u64, cx: &mut Context<Shell>) -> [AnyElement; 3] {
    let mover = |what: &str, icon: &'static str, says: &'static str, usable: bool, cx: &mut Context<Shell>| {
        let down = what == "down";
        let button = panel::icon_button(format!("rule-{what}-{number}"), icon, t(says));
        match usable {
            true => button.on_click(cx.listener(move |shell, _, _, cx| {
                shell.edit_rules(|permissions| permissions.move_rule(at, down), cx);
            })),
            false => control::disabled(button),
        }
        .into_any_element()
    };
    let up = mover("up", "icons/arrow-up.svg", "drift.permissions.moveUp", at > 0, cx);
    let down = mover(
        "down",
        "icons/arrow-down.svg",
        "drift.permissions.moveDown",
        at < last,
        cx,
    );
    let says = t("drift.permissions.remove");
    let remove = panel::icon_button(format!("rule-remove-{number}"), "icons/trash.svg", says)
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.edit_rules(|permissions| permissions.rules.retain(|(id, _)| *id != number), cx);
        }))
        .into_any_element();
    [up, down, remove]
}

/// The access a grant gives, whichever tool asked for it.
#[derive(Clone, Copy, PartialEq)]
enum Access {
    Shell,
    Files,
    Web,
    Mcp,
    Other,
}

const ACCESSES: [(Access, &str); 5] = [
    (Access::Shell, "drift.permissions.group.shell"),
    (Access::Files, "drift.permissions.group.files"),
    (Access::Web, "drift.permissions.group.web"),
    (Access::Mcp, "drift.permissions.group.mcp"),
    (Access::Other, "drift.permissions.group.other"),
];

fn access(kind: &str) -> Access {
    match kind {
        "bash" => Access::Shell,
        "read" | "edit" | "glob" | "grep" => Access::Files,
        "webfetch" | "websearch" => Access::Web,
        "mcp" => Access::Mcp,
        _ => Access::Other,
    }
}

/// The grants whose kind or text has `words`, by the access they give.
fn grouped<'a>(grants: &'a [Grant], words: &str) -> Vec<(Access, &'static str, Vec<&'a Grant>)> {
    let words = words.to_lowercase();
    let found = |grant: &&Grant| {
        let (kind, what) = grant_parts(grant);
        format!("{kind} {what}").to_lowercase().contains(&words)
    };
    ACCESSES
        .into_iter()
        .map(|(group, label)| {
            let grants = grants
                .iter()
                .filter(|grant| access(grant_parts(grant).0) == group)
                .filter(found)
                .collect::<Vec<_>>();
            (group, label, grants)
        })
        .filter(|(_, _, grants)| !grants.is_empty())
        .collect()
}

fn grants_group(shell: &Shell, permissions: &Permissions, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let title = t("drift.permissions.grants");
    let Some(workspace) = shell.granting_workspace(permissions.chosen.as_ref()) else {
        return rows::group(title, [panel::plain(t("drift.permissions.noWorkspace"))]);
    };
    let named = shell
        .workspaces
        .iter()
        .map(|entry| (entry.info.id.clone().into(), entry.info.name.clone().into()))
        .collect();
    let picker = rows::dropdown(
        "grants-workspace",
        Dropdown::one(named, workspace),
        Rc::new(|shell, key, cx| {
            if let Some(settings) = shell.settings() {
                settings.permissions.chosen = Some(key.to_string());
                settings.permissions.grants.clear();
            }
            shell.read_grants(cx);
        }),
        cx,
    );
    if permissions.grants.is_empty() {
        return rows::group_with(title, Some(picker), [panel::plain(t("drift.permissions.noGrants"))]);
    }
    let look = Look {
        placeholder: t("drift.permissions.filter").into(),
        ..Look::default()
    };
    let filter = fields::draft("grants-filter", &look, window, cx);
    let shown = grouped(&permissions.grants, &fields::text(&filter, cx));
    let field = (permissions.grants.len() >= FILTER_FROM).then(|| fields::boxed(&filter, &look));
    let all = control::button("grants-revoke", t("drift.permissions.revokeAll"), Tone::Danger)
        .on_click(cx.listener(|shell, _, _, cx| shell.revoke_grant(None, cx)));
    let bar = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(12.))
        .px(px(4.))
        .py(px(10.))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .children(field)
        .child(all)
        .into_any_element();
    let mut lines = vec![bar];
    if shown.is_empty() {
        lines.push(panel::plain(t("drift.permissions.noMatch")));
    }
    for (group, label, grants) in shown {
        lines.push(grants_heading(label, grants.len()));
        let named = matches!(group, Access::Files | Access::Other);
        lines.extend(
            grants
                .into_iter()
                .enumerate()
                .map(|(at, grant)| grant_line(grant, format!("{label}-{at}"), named, cx)),
        );
    }
    rows::group_with(title, Some(picker), lines)
}

fn grants_heading(label: &'static str, count: usize) -> AnyElement {
    div()
        .flex()
        .gap(px(8.))
        .px(px(4.))
        .pt(px(16.))
        .pb(px(6.))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .text_size(text_px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .child(t(label))
        .child(div().text_color(color::ink_faint()).child(count.to_string()))
        .into_any_element()
}

/// One grant, with the kind of call when its heading does not say it, and a button that takes it back.
fn grant_line(grant: &Grant, id: String, named: bool, cx: &mut Context<Shell>) -> AnyElement {
    let (kind, what) = grant_parts(grant);
    let kind = named.then(|| {
        div()
            .w(px(64.))
            .flex_shrink_0()
            .text_color(color::ink_faint())
            .child(kind.to_string())
    });
    let grant = grant.clone();
    let revoke = panel::line_button(format!("revoke-{id}"), "icons/trash.svg", t("drift.permissions.revoke"))
        .on_click(cx.listener(move |shell, _, _, cx| shell.revoke_grant(Some(grant.clone()), cx)));
    panel::line()
        .px(px(4.))
        .children(kind)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(type_::code_font())
                .child(what),
        )
        .child(revoke)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(kind: &str) -> Rule {
        Rule {
            kind: kind.into(),
            pattern: "*".into(),
            decision: Decision::Ask,
        }
    }

    #[test]
    fn rules_move_within_the_list_and_count_as_changed_until_saved() {
        let mut permissions = Permissions::default();
        permissions.take(vec![rule("bash"), rule("edit")]);
        permissions.move_rule(0, false);
        permissions.move_rule(1, true);
        assert_eq!(
            permissions.edited(),
            permissions.saved,
            "neither end moves past the list"
        );
        permissions.move_rule(0, true);
        assert_eq!(permissions.edited(), [rule("edit"), rule("bash")]);
        assert_ne!(permissions.edited(), permissions.saved);
    }

    #[test]
    fn grants_group_by_the_access_they_give_and_filter_by_kind_or_text() {
        let grants = [
            Grant::Subcommand {
                prefix: "cargo test".into(),
            },
            Grant::Folder {
                kind: "read".into(),
                folder: "C:/logs".into(),
            },
            Grant::Pattern(rule("task")),
        ];
        let groups =
            |words: &str| -> Vec<&str> { grouped(&grants, words).into_iter().map(|(_, label, _)| label).collect() };
        assert_eq!(
            groups(""),
            [
                "drift.permissions.group.shell",
                "drift.permissions.group.files",
                "drift.permissions.group.other"
            ]
        );
        assert_eq!(groups("CARGO"), ["drift.permissions.group.shell"]);
        assert_eq!(groups("read"), ["drift.permissions.group.files"]);
    }
}

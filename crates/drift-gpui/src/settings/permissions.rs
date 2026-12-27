//! Permissions: the rules every workspace follows, in the order they are checked, and what one workspace always
//! allows.

use std::rc::Rc;

use drift_types::permission::{Grant, Rule};
use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::fields::{self, Look};
use super::rows::{self, Dropdown};
use super::rules::{self, RuleList};
use super::{Settings, panel};
use crate::app::Shell;
use crate::attention::grant_parts;
use crate::design::control::{self, Tone};
use crate::design::{Cut as _, color, px, text_px, type_};
use crate::i18n::t;

/// A workspace with this many grants gets a box to filter them.
const FILTER_FROM: usize = 8;

#[derive(Default)]
pub struct Permissions {
    /// The rules as edited.
    rules: RuleList,
    saved: Vec<Rule>,
    /// The workspace whose grants are shown, when not the open one.
    chosen: Option<String>,
    grants: Vec<Grant>,
}

impl Permissions {
    fn take(&mut self, rules: Vec<Rule>) {
        self.rules.take(rules.clone());
        self.saved = rules;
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
        let rules = settings.permissions.rules.edited();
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
        .gap(px(rows::APART))
        .child(rules_group(&settings.permissions, window, cx))
        .child(grants_group(shell, &settings.permissions, window, cx))
        .into_any_element()
}

fn rules_group(permissions: &Permissions, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let changed = permissions.rules.edited() != permissions.saved;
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
    let edit: rules::Edit =
        Rc::new(|shell, change, cx| shell.edit_rules(|permissions| change(&mut permissions.rules), cx));
    let lines = rules::lines("rule", &permissions.rules, &edit, window, cx);
    rows::noted(
        rows::group_with(t("drift.permissions.rules"), Some(actions), lines),
        t("drift.permissions.rulesDescription"),
    )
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
        .px(px(rows::EDGE))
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
        .px(px(rows::EDGE))
        .pt(px(16.))
        .pb(px(6.))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .text_size(text_px(13.))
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
        .px(px(rows::EDGE))
        .children(kind)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(type_::code_font())
                .cut(what),
        )
        .child(revoke)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use drift_types::permission::Decision;

    use super::*;

    fn rule(kind: &str) -> Rule {
        Rule {
            kind: kind.into(),
            pattern: "*".into(),
            decision: Decision::Ask,
        }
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

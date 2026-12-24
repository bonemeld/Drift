//! Permission rules as a list to edit: Permissions has the one every workspace follows, and each agent has its own.

use std::rc::Rc;

use drift_types::permission::{Decision, Rule};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::fields::{self, Look};
use super::panel;
use super::rows::{self, Dropdown};
use crate::app::Shell;
use crate::design::{color, control, px};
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

/// The rules in the order they are checked, each with a number its text box is kept by.
#[derive(Clone, Default)]
pub struct RuleList {
    rules: Vec<(u64, Rule)>,
    numbered: u64,
}

impl RuleList {
    pub fn take(&mut self, rules: Vec<Rule>) {
        self.rules.clear();
        for rule in rules {
            self.add(rule);
        }
    }

    fn add(&mut self, rule: Rule) {
        self.numbered += 1;
        self.rules.push((self.numbered, rule));
    }

    pub fn edited(&self) -> Vec<Rule> {
        self.rules.iter().map(|(_, rule)| rule.clone()).collect()
    }

    fn move_rule(&mut self, at: usize, down: bool) {
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if to < self.rules.len() {
            self.rules.swap(at, to);
        }
    }

    fn change(&mut self, number: u64, change: impl FnOnce(&mut Rule)) {
        if let Some((_, rule)) = self.rules.iter_mut().find(|(id, _)| *id == number) {
            change(rule);
        }
    }
}

/// Hands the list being edited to a change.
pub type Edit = Rc<dyn Fn(&mut Shell, &mut dyn FnMut(&mut RuleList), &mut Context<Shell>)>;

/// A row for each rule and the button that adds one; `id` tells one list's controls from another's.
pub fn lines(id: &str, list: &RuleList, edit: &Edit, window: &mut Window, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let last = list.rules.len().saturating_sub(1);
    let mut lines: Vec<AnyElement> = list
        .rules
        .iter()
        .enumerate()
        .map(|(at, (number, rule))| {
            let buttons = rule_buttons(&format!("{id}-{number}"), (at, last), *number, edit, cx);
            rule_row(&format!("{id}-{number}"), (*number, rule), (edit, buttons), window, cx)
        })
        .collect();
    if lines.is_empty() {
        lines.push(panel::plain(t("drift.permissions.empty")));
    }
    let edit = edit.clone();
    let add =
        rows::button(format!("{id}-add"), t("drift.permissions.add")).on_click(cx.listener(move |shell, _, _, cx| {
            let rule = Rule {
                kind: "bash".into(),
                pattern: String::new(),
                decision: Decision::Ask,
            };
            edit(shell, &mut |list| list.add(rule.clone()), cx);
        }));
    lines.push(
        div()
            .flex()
            .px(px(rows::EDGE))
            .py(px(10.))
            .child(add)
            .into_any_element(),
    );
    lines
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
    id: &str,
    (number, rule): (u64, &Rule),
    (edit, buttons): (&Edit, [AnyElement; 3]),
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
    let set = edit.clone();
    let kind = rows::dropdown(
        &format!("{id}-kind"),
        Dropdown {
            width: 152.,
            ..Dropdown::one(kinds, rule.kind.clone())
        },
        Rc::new(move |shell, key, cx| {
            set(
                shell,
                &mut |list| list.change(number, |rule| rule.kind = key.to_string()),
                cx,
            );
        }),
        cx,
    );
    let decisions = vec![
        ("allow".into(), t("drift.permissions.decision.allow").into()),
        ("ask".into(), t("drift.permissions.decision.ask").into()),
        ("deny".into(), t("drift.permissions.decision.deny").into()),
    ];
    let set = edit.clone();
    let decision = rows::dropdown(
        &format!("{id}-decision"),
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
            set(
                shell,
                &mut |list| list.change(number, |rule| rule.decision = decision),
                cx,
            );
        }),
        cx,
    );
    let look = Look {
        placeholder: "git push*".into(),
        code: true,
        live: true,
        ..Look::default()
    };
    let set = edit.clone();
    let pattern = fields::saved(
        format!("{id}-pattern"),
        (&rule.pattern, look),
        Rc::new(move |shell, text, cx| {
            set(
                shell,
                &mut |list| list.change(number, |rule| rule.pattern.clone_from(&text)),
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
        .px(px(rows::EDGE))
        .py(px(8.))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .child(kind)
        .child(pattern)
        .child(decision)
        .children(buttons)
        .into_any_element()
}

fn rule_buttons(
    id: &str,
    (at, last): (usize, usize),
    number: u64,
    edit: &Edit,
    cx: &mut Context<Shell>,
) -> [AnyElement; 3] {
    let mover = |down: bool, usable: bool, cx: &mut Context<Shell>| {
        let (what, icon, says) = match down {
            true => ("down", "icons/arrow-down.svg", "drift.permissions.moveDown"),
            false => ("up", "icons/arrow-up.svg", "drift.permissions.moveUp"),
        };
        let button = panel::icon_button(format!("{id}-{what}"), icon, t(says));
        let edit = edit.clone();
        match usable {
            true => button
                .on_click(cx.listener(move |shell, _, _, cx| edit(shell, &mut |list| list.move_rule(at, down), cx))),
            false => control::disabled(button),
        }
        .into_any_element()
    };
    let up = mover(false, at > 0, cx);
    let down = mover(true, at < last, cx);
    let edit = edit.clone();
    let remove = panel::icon_button(format!("{id}-remove"), "icons/trash.svg", t("drift.permissions.remove"))
        .on_click(cx.listener(move |shell, _, _, cx| {
            edit(shell, &mut |list| list.rules.retain(|(id, _)| *id != number), cx);
        }))
        .into_any_element();
    [up, down, remove]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_move_within_the_list() {
        let rule = |kind: &str| Rule {
            kind: kind.into(),
            pattern: "*".into(),
            decision: Decision::Ask,
        };
        let mut list = RuleList::default();
        list.take(vec![rule("bash"), rule("edit")]);
        list.move_rule(0, false);
        list.move_rule(1, true);
        assert_eq!(
            list.edited(),
            [rule("bash"), rule("edit")],
            "neither end moves past the list"
        );
        list.move_rule(0, true);
        assert_eq!(list.edited(), [rule("edit"), rule("bash")]);
    }
}

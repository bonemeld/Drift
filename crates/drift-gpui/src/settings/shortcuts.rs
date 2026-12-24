//! Shortcuts: every action with its keys, which a click and a key press change, and the keys that are fixed.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, div, prelude::FluentBuilder as _, svg,
};

use super::rows;
use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px, type_};
use crate::i18n::t;
use crate::keybinds::{self, Group, KEYBINDS, Keybind};

/// The action whose next keys are being waited for, which nothing else sees meanwhile.
pub struct Capture {
    action: &'static str,
    _keys: Subscription,
}

/// Keys that mean something only where the focus is; fixed, so shown but not changed.
const FIXED: [(&str, &[(&str, &str)]); 2] = [
    (
        "drift.shortcuts.fixed.composer",
        &[
            ("Enter", "drift.shortcuts.key.send"),
            ("Shift+Enter", "drift.shortcuts.key.newline"),
            ("Alt+Enter", "drift.shortcuts.key.queue"),
            ("/  @", "drift.shortcuts.key.commands"),
        ],
    ),
    (
        "drift.shortcuts.fixed.anywhere",
        &[
            ("Ctrl+1 ... Ctrl+9", "drift.shortcuts.key.sessionDigit"),
            ("Up / Down, Enter, Esc", "drift.shortcuts.key.lists"),
        ],
    ),
];

impl Shell {
    fn capture_combo(&mut self, action: &'static str, cx: &mut Context<Self>) {
        let shell = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            let pressed = event.keystroke.clone();
            shell
                .update(cx, |shell, cx| {
                    let chosen = keybinds::combo(&pressed);
                    // A modifier alone is the start of a combo.
                    if chosen.is_none() {
                        return;
                    }
                    if pressed.key != "escape" {
                        shell
                            .prefs
                            .update(|prefs| keybinds::assign(action, chosen, &mut prefs.keybinds));
                    }
                    shell.end_capture(cx);
                })
                .ok();
        });
        if let Some(settings) = self.settings() {
            settings.capture = Some(Capture { action, _keys: keys });
        }
        cx.notify();
    }

    fn end_capture(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.capture = None;
        }
        cx.notify();
    }
}

pub fn render(shell: &Shell, capture: Option<&Capture>, cx: &mut Context<Shell>) -> AnyElement {
    let capturing = capture.map(|capture| capture.action);
    let groups: Vec<_> = Group::ALL
        .into_iter()
        .filter_map(|group| {
            let rows: Vec<_> = KEYBINDS
                .iter()
                .filter(|keybind| keybind.group == group && keybind.run.is_some())
                .map(|keybind| row(shell, keybind, capturing == Some(keybind.action), cx))
                .collect();
            (!rows.is_empty()).then(|| rows::group(t(group.title()), rows))
        })
        .collect();
    let fixed = FIXED.iter().map(|(title, keys)| {
        let rows = keys.iter().map(|(keys, label)| {
            line(t(label))
                .child(
                    div()
                        .font_family(type_::code_font())
                        .text_size(text_px(12.))
                        .text_color(color::ink_faint())
                        .child(*keys),
                )
                .into_any_element()
        });
        rows::group(t(title), rows)
    });
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .children(groups)
        .children(fixed)
        .into_any_element()
}

fn line(label: &'static str) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(px(36.))
        .px(px(rows::EDGE))
        .child(div().flex_1().min_w_0().truncate().text_size(text_px(13.)).child(label))
}

fn row(shell: &Shell, keybind: &'static Keybind, capturing: bool, cx: &mut Context<Shell>) -> AnyElement {
    let action = keybind.action;
    let shown: SharedString = match keybinds::combo_for(action, &shell.prefs.keybinds) {
        _ if capturing => format!("{}...", t("settings.shortcuts.pressKeys")).into(),
        Some(combo) => keybinds::written(combo).into(),
        None => t("settings.shortcuts.unassigned").into(),
    };
    let keys = rows::field(div())
        .id(SharedString::from(format!("keys-{action}")))
        .px(px(10.))
        .py(px(4.))
        .rounded(corner_px(6.))
        .when(capturing, |keys| keys.border_color(color::accent()))
        .text_color(if capturing { color::accent() } else { color::ink_muted() })
        .font_family(type_::code_font())
        .text_size(text_px(12.))
        .cursor_pointer()
        .when(!capturing, |keys| keys.hover(|keys| keys.text_color(color::ink())))
        .child(shown)
        .on_click(cx.listener(move |shell, _, _, cx| match capturing {
            true => shell.end_capture(cx),
            false => shell.capture_combo(action, cx),
        }));
    let clear = div()
        .id(SharedString::from(format!("unbind-{action}")))
        .flex()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(
            svg()
                .path("icons/x.svg")
                .size(icon_px(14.))
                .text_color(color::ink_faint()),
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell
                .prefs
                .update(|prefs| keybinds::assign(action, None, &mut prefs.keybinds));
            shell.end_capture(cx);
        }));
    line(t(keybind.label))
        .child(keys)
        .child(control::hinted(clear, t("settings.shortcuts.unassigned")))
        .into_any_element()
}

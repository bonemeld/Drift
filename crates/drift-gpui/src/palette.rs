//! The command palette: every action that has a shortcut here, then the workspaces, then the conversations.

use gpui_kit::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _,
};

use crate::app::Shell;
use crate::design::{Cut as _, color, corner_px, px, text_px};
use crate::i18n::t;
use crate::keybinds::{KEYBINDS, Keybind, combo_for, written};
use crate::modal::Modal;

/// How many matches are listed.
const LIMIT: usize = 60;

pub struct Palette {
    query: Entity<InputState>,
    cursor: usize,
    list: ScrollHandle,
    _typing: Subscription,
}

enum Target {
    Action(&'static Keybind),
    Workspace(String),
    Session(String),
}

struct Item {
    label: String,
    hint: String,
    target: Target,
}

impl Item {
    fn holds(&self, needle: &str) -> bool {
        self.label.to_lowercase().contains(needle) || self.hint.to_lowercase().contains(needle)
    }
}

impl Shell {
    pub fn flip_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Modal::Palette(_)) = &self.modal.open {
            return self.close_modal(cx);
        }
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t("palette.search.placeholder")));
        let typing = cx.subscribe_in(&query, window, |shell, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => shell.point_palette(|_, _| 0, cx),
            InputEvent::PressEnter { .. } => shell.pick_from_palette(None, window, cx),
            _ => {}
        });
        query.update(cx, |query, cx| query.focus(window, cx));
        self.modal.open = Some(Modal::Palette(Palette {
            query,
            cursor: 0,
            list: ScrollHandle::new(),
            _typing: typing,
        }));
        cx.notify();
    }

    fn palette_items(&self, palette: &Palette, cx: &Context<Self>) -> Vec<Item> {
        let needle = palette.query.read(cx).value().trim().to_lowercase();
        let actions = KEYBINDS
            .iter()
            .filter(|keybind| keybind.run.is_some() && keybind.action != "palette")
            .map(|keybind| Item {
                label: t(keybind.label).to_string(),
                hint: combo_for(keybind.action, &self.prefs.keybinds)
                    .map_or_else(|| t("drift.palette.action").to_string(), written),
                target: Target::Action(keybind),
            });
        let workspaces = self.workspaces.iter().map(|entry| Item {
            label: entry.info.name.clone(),
            hint: t("command.category.workspace").to_string(),
            target: Target::Workspace(entry.info.id.clone()),
        });
        let sessions = self.workspaces.iter().flat_map(|entry| {
            entry.sessions.iter().map(|session| Item {
                label: match session.title.as_str() {
                    "" => t("drift.thread.untitled").to_string(),
                    title => title.to_string(),
                },
                hint: entry.info.name.clone(),
                target: Target::Session(session.id.clone()),
            })
        });
        let all = actions.chain(workspaces).chain(sessions);
        all.filter(|item| item.holds(&needle)).take(LIMIT).collect()
    }

    /// Moves the cursor to where `to` says, given where it is and the last row.
    fn point_palette(&mut self, to: impl Fn(usize, usize) -> usize, cx: &mut Context<Self>) {
        let Some(Modal::Palette(palette)) = &self.modal.open else {
            return;
        };
        let last = self.palette_items(palette, cx).len().saturating_sub(1);
        if let Some(Modal::Palette(palette)) = &mut self.modal.open {
            palette.cursor = to(palette.cursor, last).min(last);
            palette.list.scroll_to_item(palette.cursor);
            cx.notify();
        }
    }

    /// Does what the row at `at` says, or the one under the cursor, once the palette is gone.
    fn pick_from_palette(&mut self, at: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Palette(palette)) = &self.modal.open else {
            return;
        };
        let mut items = self.palette_items(palette, cx);
        let at = at.unwrap_or(palette.cursor);
        if at >= items.len() {
            return;
        }
        self.modal.open = None;
        self.rest(window, cx);
        match items.swap_remove(at).target {
            Target::Action(keybind) => {
                if let Some(run) = keybind.run {
                    run(self, window, cx);
                }
            }
            Target::Workspace(id) => self.go_to_workspace(&id, window, cx),
            Target::Session(id) => self.open(Some(id), window, cx),
        }
        cx.notify();
    }
}

pub fn render(shell: &Shell, palette: &Palette, cx: &mut Context<Shell>) -> AnyElement {
    let items = shell.palette_items(palette, cx);
    let empty = items.is_empty().then(|| {
        div()
            .px(px(16.))
            .py(px(12.))
            .text_size(text_px(14.))
            .text_color(color::ink_faint())
            .child(t("palette.empty"))
    });
    let rows: Vec<AnyElement> = items
        .into_iter()
        .enumerate()
        .map(|(at, item)| row(at, item, at == palette.cursor, cx))
        .collect();
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .capture_action(cx.listener(|shell, _: &MoveUp, _, cx| {
            cx.stop_propagation();
            shell.point_palette(|at, _| at.saturating_sub(1), cx);
        }))
        .capture_action(cx.listener(|shell, _: &MoveDown, _, cx| {
            cx.stop_propagation();
            shell.point_palette(|at, _| at + 1, cx);
        }))
        .child(
            div()
                .flex_shrink_0()
                .px(px(4.))
                .py(px(6.))
                .border_b_1()
                .border_color(color::edge())
                .text_size(text_px(14.))
                .child(Input::new(&palette.query).appearance(false)),
        )
        .child(
            div()
                .id("palette-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&palette.list)
                .py(px(4.))
                .children(rows)
                .children(empty),
        )
        .into_any_element()
}

fn row(at: usize, item: Item, under_cursor: bool, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .id(SharedString::from(format!("palette-{at}")))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(12.))
        .mx(px(6.))
        .px(px(10.))
        .py(px(7.))
        .rounded(corner_px(6.))
        .text_size(text_px(13.))
        .cursor_pointer()
        .text_color(match under_cursor {
            true => color::ink(),
            false => color::ink_muted(),
        })
        .when(under_cursor, |row| row.bg(color::selected()))
        .on_mouse_move(cx.listener(move |shell, _, _, cx| {
            if let Some(Modal::Palette(palette)) = &mut shell.modal.open
                && palette.cursor != at
            {
                palette.cursor = at;
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |shell, _, window, cx| shell.pick_from_palette(Some(at), window, cx)))
        .child(div().flex_1().min_w_0().truncate().cut(item.label))
        .child(
            div()
                .flex_shrink_0()
                .text_size(text_px(12.))
                .text_color(color::ink_faint())
                .child(item.hint),
        )
        .into_any_element()
}

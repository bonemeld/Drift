//! Manage models, from the model picker: every model of every connected provider, each turned on or off for the
//! picker, a whole provider at once, and providers dragged into the order the picker lists them.

use std::collections::HashSet;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, svg,
};

use crate::app::Shell;
use crate::choice::{self, Offered};
use crate::design::{color, control, corner_px, icon_px, px, text_px};
use crate::i18n::{t, t_with};
use crate::modal::Modal;

pub struct Models {
    query: Entity<InputState>,
    /// Providers whose models are listed; a search lists every provider's.
    expanded: HashSet<String>,
    /// One model's details, shown in place of the list until closed.
    pub details: Option<crate::model_details::Details>,
    _typing: Subscription,
}

/// A provider being dragged to another place in the list.
#[derive(Clone)]
struct Dragged(String);

impl gpui_kit::Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Shell {
    pub fn open_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t("dialog.model.search.placeholder")));
        let typing = cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        });
        query.update(cx, |query, cx| query.focus(window, cx));
        let models = Models {
            query,
            expanded: HashSet::new(),
            details: None,
            _typing: typing,
        };
        self.modal.open = Some(Modal::Models(models));
        cx.notify();
    }

    fn show_models(&mut self, ids: Vec<String>, shown: bool, cx: &mut Context<Self>) {
        self.prefs.update(|prefs| {
            prefs.hidden_models.retain(|id| !ids.contains(id) || !shown);
            prefs.shown_models.retain(|id| !ids.contains(id) || shown);
            let list = match shown {
                true => &mut prefs.shown_models,
                false => &mut prefs.hidden_models,
            };
            for id in ids {
                if !list.contains(&id) {
                    list.push(id);
                }
            }
        });
        self.refresh_pickers(cx);
        cx.notify();
    }

    /// Puts provider `moved` before `before` in the picker's order.
    fn move_provider(&mut self, moved: String, before: String, cx: &mut Context<Self>) {
        let mut order: Vec<String> = choice::provider_order(&self.providers, &self.prefs)
            .into_iter()
            .map(|provider| provider.id.clone())
            .filter(|id| *id != moved)
            .collect();
        let at = order.iter().position(|id| *id == before).unwrap_or(order.len());
        order.insert(at, moved);
        self.prefs.update(|prefs| prefs.provider_order = order);
        self.refresh_pickers(cx);
        cx.notify();
    }

    fn fold_provider(&mut self, provider: String, cx: &mut Context<Self>) {
        if let Some(Modal::Models(models)) = &mut self.modal.open
            && !models.expanded.remove(&provider)
        {
            models.expanded.insert(provider);
        }
        cx.notify();
    }
}

/// The models a search leaves, by name, id or provider.
fn found<'a>(offered: &'a [Offered], query: &str) -> Vec<&'a Offered> {
    let needle = query.to_lowercase();
    let holds = |text: &str| text.to_lowercase().contains(&needle);
    offered
        .iter()
        .filter(|offered| {
            holds(&offered.item.label) || holds(&offered.item.id) || offered.item.group.as_deref().is_some_and(holds)
        })
        .collect()
}

pub fn render(shell: &Shell, models: &Models, cx: &mut Context<Shell>) -> AnyElement {
    if let Some(details) = &models.details {
        return crate::model_details::render(shell, details, cx);
    }
    let offered = choice::offered(&shell.providers, &shell.prefs);
    let query = models.query.read(cx).value().trim().to_string();
    let shown = found(&offered, &query);
    let mut providers: Vec<&str> = Vec::new();
    for offered in &offered {
        if !providers.contains(&offered.provider.as_str()) {
            providers.push(&offered.provider);
        }
    }
    let sections: Vec<AnyElement> = providers
        .into_iter()
        .filter_map(|provider| {
            let all: Vec<&Offered> = offered.iter().filter(|offered| offered.provider == provider).collect();
            let listed: Vec<&Offered> = shown
                .iter()
                .copied()
                .filter(|offered| offered.provider == provider)
                .collect();
            if listed.is_empty() {
                return None;
            }
            let open = !query.is_empty() || models.expanded.contains(provider);
            Some(section(shell, &all, listed, open, cx))
        })
        .collect();
    let empty = sections.is_empty().then(|| {
        div()
            .py(px(32.))
            .text_center()
            .text_size(text_px(14.))
            .text_color(color::ink_faint())
            .child(t("dialog.model.empty"))
    });
    let close = div()
        .id("models-close")
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .child(
            svg()
                .path("icons/x.svg")
                .size(icon_px(16.))
                .text_color(color::ink_faint()),
        )
        .on_click(cx.listener(|shell, _, _, cx| shell.close_modal(cx)));

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(20.))
                .py(px(16.))
                .border_b_1()
                .border_color(color::edge())
                .child(
                    div()
                        .text_size(text_px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("dialog.model.manage")),
                )
                .child(close),
        )
        .child(
            div()
                .px(px(16.))
                .py(px(12.))
                .border_b_1()
                .border_color(color::edge())
                .child(Input::new(&models.query)),
        )
        .child(
            div()
                .id("models-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(sections)
                .children(empty),
        )
        .into_any_element()
}

fn section(shell: &Shell, all: &[&Offered], listed: Vec<&Offered>, open: bool, cx: &mut Context<Shell>) -> AnyElement {
    let provider = all.first().map_or("", |offered| offered.provider.as_str());
    let enabled = all.iter().filter(|offered| offered.visible(&shell.prefs)).count();
    let every = enabled == all.len();
    let ids: Vec<String> = all.iter().map(|offered| offered.item.id.clone()).collect();
    let name = all
        .first()
        .and_then(|offered| offered.item.group.clone())
        .unwrap_or_else(|| t("dialog.provider.group.other").to_string());
    let count = t_with(
        "drift.model.enabledCount",
        &[("enabled", &enabled.to_string()), ("total", &all.len().to_string())],
    );
    let chevron = match open {
        true => "icons/chevron-down.svg",
        false => "icons/chevron-right.svg",
    };
    let switch = control::toggle(SharedString::from(format!("models-all-{provider}")), every).on_click(cx.listener(
        move |shell, _, _, cx| {
            cx.stop_propagation();
            shell.show_models(ids.clone(), !every, cx);
        },
    ));
    let switch = control::hinted(
        switch,
        t_with("dialog.model.manage.provider.toggle", &[("provider", &name)]),
    );
    let (folded, moved, before) = (provider.to_string(), provider.to_string(), provider.to_string());
    let head = div()
        .id(SharedString::from(format!("models-{provider}")))
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(px(48.))
        .px(px(12.))
        .cursor_pointer()
        .hover(|head| head.bg(color::raised().opacity(0.5)))
        .on_drag(Dragged(moved), |dragged, _, _, cx| cx.new(|_| dragged.clone()))
        .drag_over::<Dragged>(|head, _, _, _| head.border_t_2().border_color(color::accent()))
        .on_drop(cx.listener(move |shell, dragged: &Dragged, _, cx| {
            if dragged.0 != before {
                shell.move_provider(dragged.0.clone(), before.clone(), cx);
            }
        }))
        .on_click(cx.listener(move |shell, _, _, cx| shell.fold_provider(folded.clone(), cx)))
        .child(svg().path(chevron).size(icon_px(14.)).text_color(color::ink_faint()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(text_px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(name),
        )
        .child(
            div()
                .flex_shrink_0()
                .rounded_full()
                .bg(color::raised())
                .px(px(8.))
                .py(px(2.))
                .text_size(text_px(10.4))
                .text_color(color::ink_faint())
                .child(count),
        )
        .child(switch);
    let rows = open.then(|| {
        div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(color::edge())
            .bg(color::overlay().opacity(0.3))
            .p(px(6.))
            .children(listed.into_iter().map(|offered| model_row(shell, offered, cx)))
    });

    div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(corner_px(12.))
        .border_1()
        .border_color(color::edge())
        .bg(color::surface().opacity(0.2))
        .child(head)
        .children(rows)
        .into_any_element()
}

fn model_row(shell: &Shell, offered: &Offered, cx: &mut Context<Shell>) -> AnyElement {
    let on = offered.visible(&shell.prefs);
    let id = offered.item.id.clone();
    let flip = move |shell: &mut Shell, cx: &mut Context<Shell>| shell.show_models(vec![id.clone()], !on, cx);
    let flip_row = flip.clone();
    div()
        .id(SharedString::from(format!("model-{}", offered.item.id)))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(corner_px(8.))
        .px(px(8.))
        .py(px(8.))
        .cursor_pointer()
        .hover(|row| row.bg(color::raised().opacity(0.6)))
        .on_click(cx.listener(move |shell, _, _, cx| flip_row(shell, cx)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(text_px(14.))
                        .child(offered.item.label.clone()),
                )
                .children(offered.item.detail.clone().map(|detail| {
                    div()
                        .truncate()
                        .text_size(text_px(10.9))
                        .text_color(color::ink_faint())
                        .child(detail)
                })),
        )
        .child(details_button(&offered.item.id, cx))
        .child(
            control::toggle(SharedString::from(format!("model-on-{}", offered.item.id)), on).on_click(cx.listener(
                move |shell, _, _, cx| {
                    cx.stop_propagation();
                    flip(shell, cx);
                },
            )),
        )
        .into_any_element()
}

fn details_button(id: &str, cx: &mut Context<Shell>) -> impl IntoElement {
    let id = id.to_string();
    let button = div()
        .id(SharedString::from(format!("model-details-{id}")))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .child(
            svg()
                .path("icons/sliders-horizontal.svg")
                .size(icon_px(16.))
                .text_color(color::ink_faint()),
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            cx.stop_propagation();
            shell.open_model_details(&id, cx);
        }));
    control::hinted(button, t("drift.model.details"))
}

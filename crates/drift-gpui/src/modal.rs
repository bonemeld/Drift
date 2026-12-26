//! A dialog over the window, one at a time: Escape or a click outside it closes it.

use std::rc::Rc;
use std::sync::Arc;

use drift_types::api::WorkspacePatch;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, FontWeight, Image, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, black, div, img, prelude::FluentBuilder as _, relative,
};

use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{Area, color, corner_px, motion, px, slim, text_px, within};
use crate::i18n::t;

pub enum Modal {
    RemoveWorkspace {
        id: String,
        name: String,
    },
    EditWorkspace {
        id: String,
        path: String,
        /// A `data:` image URL, or empty for the initials tile.
        icon: String,
        preview: Option<Arc<Image>>,
    },
    Archive(crate::archive::Archive),
    Models(crate::models::Models),
    Settings(Box<crate::settings::Settings>),
    Palette(crate::palette::Palette),
    /// How full the conversation's context is, as a phone shows it.
    Meter(String),
    Folders(crate::folders::Picker),
    /// The computers this one drives, and what the dialog hears of them.
    Computers {
        computers: Entity<crate::computers::Computers>,
        _heard: Subscription,
    },
}

pub struct ModalState {
    pub open: Option<Modal>,
    /// The one text box a dialog has: a workspace's name.
    name: Entity<InputState>,
    focus: FocusHandle,
    /// A dialog was just closed, so the next draw puts the keyboard back in the composer.
    pub closed: bool,
}

impl ModalState {
    /// Puts the keyboard in the open dialog, so Escape reaches it.
    pub fn focus_dialog(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        self.focus.focus(window, cx);
    }

    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> (Self, Subscription) {
        let name = cx.new(|cx| InputState::new(window, cx));
        let typing = cx.subscribe_in(&name, window, |shell, _, event: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                shell.confirm_modal(cx);
            }
        });
        let state = Self {
            open: None,
            name,
            focus: cx.focus_handle(),
            closed: false,
        };
        (state, typing)
    }
}

impl Shell {
    pub fn open_modal(&mut self, modal: Modal, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let modal = match modal {
            Modal::EditWorkspace { id, path, icon, .. } => Modal::EditWorkspace {
                preview: crate::app::workspace_icon(&icon),
                id,
                path,
                icon,
            },
            other => other,
        };
        self.modal.open = Some(modal);
        match name {
            Some(name) => self.modal.name.update(cx, |input, cx| {
                input.set_value(name, window, cx);
                input.focus(window, cx);
            }),
            None => self.modal.focus.focus(window, cx),
        }
        cx.notify();
    }

    #[cfg(feature = "snapshot")]
    pub fn stage_modal(&mut self, stage: &str, workspace_id: String, window: &mut Window, cx: &mut Context<Self>) {
        match stage {
            "edit-workspace" => self.edit_workspace(workspace_id, window, cx),
            _ => self.ask_remove_workspace(workspace_id, window, cx),
        }
    }

    /// Closes the dialog, or steps back from a model's details to the model manager.
    pub fn close_modal(&mut self, cx: &mut Context<Self>) {
        if let Some(Modal::Models(models)) = &mut self.modal.open
            && models.details.take().is_some()
        {
            return cx.notify();
        }
        self.modal.open = None;
        self.modal.closed = true;
        cx.notify();
    }

    pub fn set_modal_icon(&mut self, url: String, cx: &mut Context<Self>) {
        if let Some(Modal::EditWorkspace { icon, preview, .. }) = &mut self.modal.open {
            *preview = crate::app::workspace_icon(&url);
            *icon = url;
            cx.notify();
        }
    }

    /// The dialog's own action: remove the workspace, or save its name and icon.
    pub fn confirm_modal(&mut self, cx: &mut Context<Self>) {
        match self.modal.open.take() {
            Some(Modal::RemoveWorkspace { id, .. }) => self.remove_workspace(id, cx),
            Some(Modal::EditWorkspace { id, icon, .. }) => {
                let name = self.modal.name.read(cx).value().trim().to_string();
                let patch = WorkspacePatch {
                    name: (!name.is_empty()).then_some(name),
                    icon: Some(icon),
                    ..Default::default()
                };
                self.patch_workspace(id, patch, cx);
            }
            _ => {}
        }
        self.modal.closed = true;
        cx.notify();
    }
}

fn buttons(confirm: &'static str, tone: Tone, cx: &mut Context<Shell>) -> impl IntoElement {
    div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(
            control::button("modal-cancel", t("common.cancel"), Tone::Plain)
                .on_click(cx.listener(|shell, _, _, cx| shell.close_modal(cx))),
        )
        .child(
            control::button("modal-confirm", t(confirm), tone)
                .on_click(cx.listener(|shell, _, _, cx| shell.confirm_modal(cx))),
        )
}

fn edit_body(
    shell: &Shell,
    path: &str,
    icon: &str,
    preview: Option<&Arc<Image>>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let typed = shell.modal.name.read(cx).value().to_string();
    let tile = match preview {
        Some(image) => img(image.clone())
            .size(px(48.))
            .rounded(corner_px(8.))
            .into_any_element(),
        None => div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(48.))
            .rounded(corner_px(8.))
            .bg(color::raised())
            .text_size(text_px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color::ink_muted())
            .child(crate::sidebar::initials(&typed))
            .into_any_element(),
    };
    let choose = control::button("modal-image", t("drift.workspace.changeImage"), Tone::Plain)
        .on_click(cx.listener(|shell, _, window, cx| shell.pick_workspace_icon(window, cx)));
    let initials = (!icon.is_empty()).then(|| {
        control::button("modal-initials", t("drift.workspace.useInitials"), Tone::Plain)
            .on_click(cx.listener(|shell, _, _, cx| shell.set_modal_icon(String::new(), cx)))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(
            div()
                .text_size(text_px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t("dialog.project.edit.title")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(tile)
                .child(div().flex().flex_col().gap(px(6.)).child(choose).children(initials)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(text_px(11.))
                        .text_color(color::ink_faint())
                        .child(t("dialog.project.edit.name").to_uppercase()),
                )
                .child(Input::new(&shell.modal.name)),
        )
        .child(
            div()
                .text_size(text_px(11.))
                .text_color(color::ink_faint())
                .child(path.to_string()),
        )
        .child(buttons("common.save", Tone::Primary, cx))
        .into_any_element()
}

fn remove_body(name: &str, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .text_size(text_px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("{} {name}", t("drift.workspace.remove"))),
        )
        .child(
            div()
                .text_size(text_px(12.))
                .text_color(color::ink_muted())
                .child(t("drift.workspace.removeHint")),
        )
        .child(buttons("drift.workspace.remove", Tone::Danger, cx))
        .into_any_element()
}

fn computers_body(computers: &Entity<crate::computers::Computers>) -> AnyElement {
    div()
        .id("computers-dialog")
        .flex()
        .flex_col()
        .gap(px(16.))
        .p(px(20.))
        .overflow_y_scroll()
        .child(
            div()
                .text_size(text_px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t("drift.computers.title")),
        )
        .child(computers.clone())
        .into_any_element()
}

/// A dialog that lists things comes with its own margins.
fn listing(modal: &Modal) -> bool {
    !matches!(
        modal,
        Modal::RemoveWorkspace { .. } | Modal::EditWorkspace { .. } | Modal::Meter(_)
    )
}

fn padded(modal: &Modal, body: AnyElement) -> AnyElement {
    match listing(modal) {
        true => body,
        false => div().p(px(16.)).child(body).into_any_element(),
    }
}

pub fn render(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let modal = shell.modal.open.as_ref()?;
    let body = match modal {
        Modal::RemoveWorkspace { name, .. } => remove_body(name, cx),
        Modal::EditWorkspace {
            path, icon, preview, ..
        } => edit_body(shell, path, icon, preview.as_ref(), cx),
        Modal::Archive(archive) => crate::archive::render(shell, archive, cx),
        Modal::Models(models) => crate::models::render(shell, models, cx),
        Modal::Settings(settings) => within(Area::Settings, || crate::settings::render(shell, settings, window, cx)),
        Modal::Palette(palette) => crate::palette::render(shell, palette, cx),
        Modal::Meter(session) => crate::meter::details(shell, session, cx),
        Modal::Folders(picker) => crate::folders::render(picker, cx),
        Modal::Computers { computers, .. } => computers_body(computers),
    };
    if slim() && !Shell::fills_window(modal) {
        let shell = cx.weak_entity();
        let pulled = Rc::new(move |_: &mut Window, cx: &mut App| {
            shell.update(cx, |shell, cx| shell.close_modal(cx)).ok();
        });
        let sheet = crate::phone::sheet("modal-sheet", padded(modal, body), pulled, window, cx);
        let close = cx.listener(|shell, _, _, cx| shell.close_modal(cx));
        let cover = div().id("modal").absolute().inset_0().on_click(close).child(sheet);
        return Some(cover.into_any_element());
    }
    let palette = matches!(modal, Modal::Palette(_));
    let listing = listing(modal);
    let width = match modal {
        Modal::Models(_) => 560.,
        Modal::Palette(_) => 544.,
        Modal::Archive(_) | Modal::Folders(_) | Modal::Computers { .. } => 512.,
        _ => 384.,
    };
    let card = div()
        .id("modal-card")
        .occlude()
        .flex()
        .flex_col()
        .w(px(width))
        .max_h(relative(if listing { 0.8 } else { 0.7 }))
        .overflow_hidden()
        .rounded(corner_px(12.))
        .border_1()
        .border_color(color::edge_strong())
        .bg(color::overlay())
        .shadow_lg()
        .when(!listing, |card| card.p(px(16.)))
        .when(palette, |card| card.top(relative(0.18)).max_h(relative(0.5)))
        .when(matches!(modal, Modal::Settings(_)), |card| {
            card.bg(color::surface())
                .w(relative(0.96))
                .max_w(px(1080.))
                .h(relative(0.94))
                .max_h(px(896.))
                .when(slim(), |card| card.size_full().max_h_full().rounded_none().border_0())
        })
        .text_color(color::ink())
        .child(body);
    let card = card.on_mouse_down(
        MouseButton::Left,
        cx.listener(|shell, _, window, cx| {
            cx.stop_propagation();
            // A click beside a settings box leaves it, which saves it.
            if matches!(shell.modal.open, Some(Modal::Settings(_))) && !window.default_prevented() {
                shell.modal.focus_dialog(window, cx);
            }
        }),
    );
    let card = motion::settle_in(card, "modal-settle", motion::ENTER);
    let overlay = div()
        .id("modal")
        .track_focus(&shell.modal.focus)
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .when(palette, |overlay| overlay.items_start())
        .justify_center()
        .bg(black().opacity(0.5))
        .occlude()
        .on_mouse_down(MouseButton::Left, cx.listener(|shell, _, _, cx| shell.close_modal(cx)))
        .on_key_down(cx.listener(|shell, event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                shell.close_modal(cx);
            }
        }))
        .child(card);
    Some(motion::fade_in(overlay, "modal-fade", motion::ENTER).into_any_element())
}

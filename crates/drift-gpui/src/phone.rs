//! The window on a phone: one screen at a time. The list of conversations opens one over itself, a panel covers the
//! conversation, and going back undoes the last of these.

use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Edges, Entity, InteractiveElement as _, IntoElement as _, Keystroke,
    ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled as _, Window, black, div, svg,
};

use crate::app::Shell;
use crate::design::{color, corner_px, icon_px, motion, px, text_px};
use crate::i18n::t;
use crate::modal::Modal;
use crate::picker::Picker;

/// Under this the window shows one thing at a time.
const NARROW: f32 = 640.;
/// The least a keyboard takes of the window's height.
const KEYBOARD: Pixels = gpui_kit::px(120.);
/// How much of the window a sheet leaves uncovered.
const LEFT: f32 = 0.88;

/// Takes the window's size for what is drawn next, saying whether it is a phone's.
pub fn measure(window: &Window) -> bool {
    let narrow = window.viewport_size().width < gpui_kit::px(NARROW);
    crate::design::set_slim(narrow);
    narrow
}

/// How much of the window is seen, to tell when the phone's keyboard goes away: it covers the page in a browser, and
/// shrinks it in the app.
#[derive(Default)]
pub struct Room {
    width: Pixels,
    height: Pixels,
    tallest: Pixels,
    typing: bool,
}

impl Room {
    /// Whether the keyboard just went away.
    fn regained(&mut self, window: &Window) -> bool {
        self.seen(window.viewport_size().width, window.visual_viewport_bounds().bottom())
    }

    /// What is left once `rest` is on screen too, within `least` and `most`.
    pub fn left(&self, rest: Pixels, least: Pixels, most: Pixels) -> Pixels {
        (self.height - rest).clamp(least, most)
    }

    fn seen(&mut self, width: Pixels, height: Pixels) -> bool {
        if width != self.width {
            *self = Self {
                width,
                ..Self::default()
            };
        }
        self.height = height;
        self.tallest = self.tallest.max(height);
        let typing = self.tallest - height > KEYBOARD;
        std::mem::replace(&mut self.typing, typing) && !typing
    }
}

/// How far in from each edge the window is seen: past the device's bars, its camera and its keyboard.
pub fn edges(window: &Window) -> Edges<Pixels> {
    let mut edges = window.insets().effective();
    let covered = window.viewport_size().height - window.visual_viewport_bounds().bottom();
    edges.bottom = edges.bottom.max(covered);
    edges
}

/// Whether what has the keyboard is in a part named `context`.
fn focus_in(window: &Window, context: &str) -> bool {
    window.context_stack().iter().any(|part| part.contains(context))
}

/// Whether a menu has the keyboard, as each does while it is open.
fn menu_open(window: &Window) -> bool {
    focus_in(window, "PopupMenu")
}

/// A panel beside the conversation, or over it where there is no room beside.
pub fn covering(panel: Div) -> Div {
    match crate::design::slim() {
        true => panel.absolute().inset_0().size_full().border_l_0().occlude(),
        false => panel,
    }
}

/// `content` drawn up from the foot of the window, everything behind it dimmed.
pub fn sheet(id: &'static str, content: AnyElement, window: &Window) -> AnyElement {
    let edges = edges(window);
    let card = div()
        .occlude()
        .flex()
        .flex_col()
        .w_full()
        .max_h(gpui_kit::relative(LEFT))
        .overflow_hidden()
        .rounded_t(corner_px(18.))
        .border_t_1()
        .border_color(color::edge())
        .bg(color::overlay())
        .pb(edges.bottom)
        .child(
            div()
                .flex_shrink_0()
                .mx_auto()
                .my(px(8.))
                .w(px(36.))
                .h(px(4.))
                .rounded_full()
                .bg(color::edge_strong()),
        )
        .child(content);
    let cover = div()
        .occlude()
        .flex()
        .flex_col()
        .justify_end()
        .w(window.viewport_size().width)
        .h(window.viewport_size().height)
        .bg(black().opacity(0.5))
        .child(card);
    motion::fade_in(cover, id, motion::ENTER).into_any_element()
}

/// A button of the phone's header, large enough for a thumb.
fn thumb(id: &'static str, icon: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(44.))
        .rounded_full()
        .cursor_pointer()
        .active(|button| button.bg(color::raised()))
        .child(svg().path(icon).size(icon_px(20.)).text_color(color::ink_muted()))
}

impl Shell {
    /// Lets go of the box typed into once the user puts the keyboard away, or closing a menu would bring it back.
    pub fn follow_keyboard(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.room.regained(window) {
            cx.defer_in(window, |_, window, cx| {
                if focus_in(window, "Input") {
                    window.blur(cx);
                }
            });
        }
    }

    /// Undoes the last thing opened over the list of conversations; false when only the list is left.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match () {
            _ if menu_open(window) => {
                let escape = Keystroke::parse("escape").expect("a key's name");
                window.defer(cx, |window, cx| {
                    window.dispatch_keystroke(escape, cx);
                });
            }
            _ if self.lightbox.is_some() => self.close_lightbox(cx),
            _ if self.preview.is_some() => self.close_preview(cx),
            _ if self.close_pickers(window, cx) => {}
            _ if self.settings().is_some_and(|settings| settings.leave_section()) => cx.notify(),
            _ if self.modal.open.is_some() => self.close_modal(cx),
            _ if self.transcript.read(cx).finding() => self.close_find(window, cx),
            _ if self.review.is_some() => self.close_review(cx),
            _ if self.browser_open() => self.toggle_browser(cx),
            _ if self.debug.is_some() => self.toggle_debug(cx),
            _ if !self.listing => {
                self.listing = true;
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    /// Closes whatever covers the conversation, for one opened from outside the window.
    pub fn uncover(&mut self, cx: &mut Context<Self>) {
        self.close_lightbox(cx);
        self.close_preview(cx);
        self.close_modal(cx);
        if crate::design::slim() {
            self.close_review(cx);
        }
    }

    /// Whether going back would do anything.
    pub fn deep(&self, window: &Window, cx: &App) -> bool {
        !self.listing
            || self.modal.open.is_some()
            || self.preview.is_some()
            || self.pickers_open(cx)
            || menu_open(window)
    }

    /// The conversation's header: back to the list, what is open and where, and the rest behind one button.
    pub fn render_phone_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let bar = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(px(52.))
            .px(px(4.))
            .border_b_1()
            .border_color(color::edge_soft())
            .child(
                thumb("phone-back", "icons/arrow-left.svg").on_click(cx.listener(|shell, _, window, cx| {
                    shell.back(window, cx);
                })),
            );
        if self.transcript.read(cx).finding() {
            return bar
                .child(div().flex_1())
                .children(self.render_find(cx))
                .into_any_element();
        }
        let place = self
            .workspaces
            .iter()
            .find(|entry| self.selected_workspace.as_deref() == Some(entry.info.id.as_str()))
            .map(|entry| {
                div()
                    .truncate()
                    .text_size(text_px(11.5))
                    .text_color(color::ink_faint())
                    .child(entry.info.name.clone())
            });
        let title = self
            .header_title(cx)
            .unwrap_or_else(|| div().child(t("command.session.new")).into_any_element());
        bar.child(div().flex_1().min_w_0().child(title).children(place))
            .children(crate::meter::render(self, cx))
            .child(self.phone_menu(cx))
            .into_any_element()
    }

    fn phone_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        type Act = fn(&mut Shell, &mut Window, &mut Context<Shell>);
        let shell = cx.weak_entity();
        let open = self.open_session(cx).is_some();
        let rows: [(&'static str, &'static str, bool, Act); 4] = [
            (
                "drift.shortcuts.findInSession",
                "icons/search.svg",
                open,
                |shell, window, cx| shell.open_find(window, cx),
            ),
            ("drift.review.open", "icons/file-diff.svg", true, |shell, _, cx| {
                shell.toggle_review(cx)
            }),
            ("drift.browser.open", "icons/globe.svg", open, |shell, _, cx| {
                shell.toggle_browser(cx)
            }),
            (
                "command.session.new",
                "icons/square-pen.svg",
                true,
                |shell, window, cx| {
                    if let Some(workspace) = shell.selected_workspace.clone() {
                        shell.new_chat(workspace, window, cx);
                    }
                },
            ),
        ];
        Button::new("phone-menu")
            .ghost()
            .size(px(44.))
            .icon(Icon::empty().path("icons/ellipsis-vertical.svg"))
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopRight, move |menu, _, _| {
                rows.iter().filter(|(_, _, shown, _)| *shown).fold(
                    menu.min_w(px(220.)),
                    |menu, &(label, icon, _, act)| {
                        let shell = shell.clone();
                        menu.item(crate::menus::entry(t(label)).icon(Icon::empty().path(icon)).on_click(
                            move |_, window, cx| {
                                shell.update(cx, |shell, cx| act(shell, window, cx)).ok();
                            },
                        ))
                    },
                )
            })
            .into_any_element()
    }

    fn pickers(&self) -> [&Entity<Picker>; 4] {
        [
            &self.agent_picker,
            &self.model_picker,
            &self.level_picker,
            &self.review_source,
        ]
    }

    fn pickers_open(&self, cx: &App) -> bool {
        self.pickers().iter().any(|picker| picker.read(cx).is_open())
    }

    fn close_pickers(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.pickers_open(cx);
        for picker in self.pickers() {
            picker.update(cx, |picker, cx| picker.close(window, cx));
        }
        open
    }

    /// The window's own colour, seen behind a phone's bars: that of what fills it.
    pub fn behind(&self, slim: bool) -> gpui_kit::Hsla {
        match &self.modal.open {
            Some(modal) if slim && Self::fills_window(modal) => color::overlay(),
            _ if slim && self.listing => color::sidebar(),
            _ => color::bg(),
        }
    }

    /// Settings fill a phone's window; any other dialog is a sheet.
    pub fn fills_window(modal: &Modal) -> bool {
        matches!(modal, Modal::Settings(_))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::Room;

    #[test]
    fn a_keyboard_going_away_is_told_once() {
        let mut room = Room::default();
        let told: Vec<bool> = [800., 500., 800., 800., 760., 800.]
            .into_iter()
            .map(|height| room.seen(px(360.), px(height)))
            .collect();

        assert_eq!(told, [false, false, true, false, false, false]);
        // Turned on its side.
        assert!(!room.seen(px(800.), px(360.)));
        assert!(!room.seen(px(360.), px(800.)));
    }
}

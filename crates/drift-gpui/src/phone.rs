//! The window on a phone: the conversation, with the list of them in a drawer (`drawer.rs`) and a panel or a sheet
//! over it. Going back undoes the last of these.

use std::rc::Rc;

use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Edges, Entity, HitboxBehavior, InteractiveElement as _, IntoElement as _, Keystroke,
    ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled as _, TouchDragEvent, TouchPhase, Window,
    black, canvas, div, svg,
};

use crate::app::Shell;
use crate::design::{color, corner_px, icon_px, motion, px};
use crate::i18n::t;
use crate::modal::Modal;
use crate::picker::Picker;

/// Under this the window shows one thing at a time.
pub const NARROW: f32 = 640.;
/// The least a keyboard takes of the window's height.
const KEYBOARD: Pixels = gpui_kit::px(120.);
/// How much of the window a sheet leaves uncovered.
const LEFT: f32 = 0.88;
/// How dark what is behind a sheet gets.
const DIM: f32 = 0.5;
/// How far a sheet is pulled down to close it.
const PULLED: f32 = 90.;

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

/// The conversation's own colour under what dims it.
fn dimmed() -> gpui_kit::Hsla {
    motion::mix(color::bg(), black(), DIM)
}

/// What a sheet does when it is pulled down.
pub type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// The top of a sheet: pulled down it takes the sheet along, and far enough closes it.
fn grip(id: &'static str, close: Close, window: &mut Window, cx: &mut App) -> (Pixels, AnyElement) {
    let pulled = window.use_keyed_state((id, 7usize), cx, |_, _| None::<Pixels>);
    let down = pulled.read(cx).unwrap_or_default();
    let listen = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                let begins = event.phase == TouchPhase::Started;
                let own = if begins {
                    hitbox.is_hovered(window)
                } else {
                    pulled.read(cx).is_some()
                };
                if !phase.bubble() || !own {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                let by = (event.position.y - event.start_position.y).max(Pixels::ZERO);
                let on = matches!(event.phase, TouchPhase::Started | TouchPhase::Moved);
                pulled.update(cx, |pulled, cx| {
                    *pulled = on.then_some(by);
                    cx.notify();
                });
                if event.phase == TouchPhase::Ended && by > px(PULLED) {
                    close(window, cx);
                }
            });
        },
    );
    let bar = div().w(px(36.)).h(px(4.)).rounded_full().bg(color::edge_strong());
    let grip = div()
        .relative()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(px(28.))
        .child(bar)
        .child(listen.absolute().size_full());
    (down, grip.into_any_element())
}

/// `content` drawn up from the foot of the window, everything behind it dimmed.
pub fn sheet(id: &'static str, content: AnyElement, close: Close, window: &mut Window, cx: &mut App) -> AnyElement {
    let (down, grip) = grip(id, close, window, cx);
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
        .relative()
        .top(down)
        .child(grip)
        .child(content);
    let cover = div()
        .occlude()
        .flex()
        .flex_col()
        .justify_end()
        .w(window.viewport_size().width)
        .h(window.viewport_size().height)
        .bg(black().opacity(DIM))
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

    /// Undoes the last thing opened over the conversation; false when only that is left.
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
            _ if self.drawer.open() => self.show_drawer(false, cx),
            _ if self.transcript.read(cx).finding() => self.close_find(window, cx),
            _ if self.review.is_some() => self.close_review(cx),
            _ if self.browser_open() => self.toggle_browser(cx),
            _ if self.debug.is_some() => self.toggle_debug(cx),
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
        self.drawer.open()
            || self.modal.open.is_some()
            || self.covered(cx)
            || self.pickers_open(cx)
            || menu_open(window)
    }

    /// Whether a panel with a header of its own fills a phone's window.
    pub fn paneled(&self) -> bool {
        self.review.is_some() || self.browser_open() || self.debug.is_some()
    }

    /// Whether something fills the window over the conversation, or its header is a search.
    pub fn covered(&self, cx: &App) -> bool {
        self.lightbox.is_some() || self.preview.is_some() || self.paneled() || self.transcript.read(cx).finding()
    }

    /// The conversation's header: the drawer, what is open, how full it is, a new one, and the rest behind one button.
    pub fn render_phone_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let bar = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(px(52.))
            .px(px(4.))
            .border_b_1()
            .border_color(color::edge_soft())
            .child(match self.covered(cx) {
                true => thumb("phone-back", "icons/arrow-left.svg").on_click(cx.listener(|shell, _, window, cx| {
                    shell.back(window, cx);
                })),
                false => thumb("phone-drawer", "icons/menu.svg").on_click(cx.listener(|shell, _, window, cx| {
                    window.blur(cx);
                    shell.show_drawer(true, cx);
                })),
            });
        if self.transcript.read(cx).finding() {
            return bar.pr(px(8.)).children(self.render_find(cx)).into_any_element();
        }
        let title = self
            .header_title(cx)
            .unwrap_or_else(|| div().child(t("command.session.new")).into_any_element());
        let new = self
            .selected_workspace
            .clone()
            .filter(|_| self.open_session(cx).is_some());
        let new = new.map(|workspace| {
            thumb("phone-new", "icons/square-pen.svg").on_click(cx.listener(move |shell, _, window, cx| {
                shell.new_chat(workspace.clone(), window, cx);
            }))
        });
        bar.child(div().flex_1().min_w_0().px(px(4.)).child(title))
            .children(crate::meter::render(self, cx))
            .children(new)
            .child(self.phone_menu(cx))
            .into_any_element()
    }

    fn phone_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        type Act = fn(&mut Shell, &mut Window, &mut Context<Shell>);
        let shell = cx.weak_entity();
        let open = self.open_session(cx).is_some();
        let rows: [(&'static str, &'static str, bool, Act); 5] = [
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
            ("drift.thread.rename", "icons/pencil.svg", open, |shell, window, cx| {
                shell.rename_in_header(window, cx)
            }),
            (
                "command.session.archive",
                "icons/archive.svg",
                open,
                |shell, window, cx| shell.archive_open(window, cx),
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
                        menu.item(crate::menus::marked(t(label), icon).on_click(move |_, window, cx| {
                            shell.update(cx, |shell, cx| act(shell, window, cx)).ok();
                        }))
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

    pub fn pickers_open(&self, cx: &App) -> bool {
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
    pub fn behind(&self, slim: bool, cx: &App) -> gpui_kit::Hsla {
        match &self.modal.open {
            Some(Modal::Settings(settings)) if slim && !settings.lists(cx) => color::surface(),
            Some(Modal::Settings(_)) if slim => color::bg(),
            _ if !slim => color::bg(),
            Some(_) => dimmed(),
            None if self.pickers_open(cx) => dimmed(),
            None if self.drawer.open() => color::sidebar(),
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

//! A chip that opens a list to choose one thing from: a search box, groups, and the keyboard all the way.

use gpui_kit::base::Popup;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, MouseDownEvent, ParentElement as _, Pixels, Point, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, anchored, deferred, div,
    prelude::FluentBuilder as _, svg,
};

use crate::design::{color, control, corner_px, icon_px, motion, px, reach, slim, text_px, touch};
use crate::i18n::{reword, t};

/// The panel's width, the web app's `w-72`.
const WIDTH: f32 = 288.;
/// How far a click may land from the press that closed the list and still be that same press.
const SAME_PRESS: f32 = 12.;

#[derive(Clone, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub label: String,
    /// A second, smaller line: a warning or a fact about the choice.
    pub detail: Option<String>,
    /// Items in a row with the same group sit under one heading.
    pub group: Option<String>,
    /// Said when the pointer rests on the item.
    pub hint: Option<String>,
}

pub enum PickerEvent {
    Picked(String),
    Closed,
    /// The button beside the search box: manage what the list offers.
    Manage,
    /// The switch below the list.
    Footer,
}

/// A switch below the list that belongs with the choice, such as Ultra beside the level.
#[derive(Clone, PartialEq)]
pub struct Footer {
    pub label: SharedString,
    pub icon: &'static str,
    pub hint: SharedString,
    pub on: bool,
}

pub struct Picker {
    name: &'static str,
    /// The key of what is being chosen, said when the pointer rests on the chip.
    label: &'static str,
    items: Vec<Item>,
    selected: Option<String>,
    /// What the chip says when the chosen thing is not in the list.
    fallback: String,
    open: bool,
    cursor: usize,
    query: Entity<InputState>,
    list: ScrollHandle,
    /// Where the press that closed the list landed, so the click it becomes does not open it again.
    closed_by: Option<Point<Pixels>>,
    /// Said by a button beside the search box that manages what the list offers; none when nothing does.
    manage: Option<&'static str>,
    /// An icon before the chip's text, in its own colour: the provider's mark, or Ultra's.
    mark: Option<(SharedString, Hsla)>,
    footer: Option<Footer>,
    _typing: Subscription,
}

impl EventEmitter<PickerEvent> for Picker {}

impl Picker {
    /// Says its own words again, the language having changed.
    pub fn reword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        reword(&self.query, "common.search.placeholder", window, cx);
    }

    pub fn new(name: &'static str, label: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t("common.search.placeholder")));
        let typing = cx.subscribe_in(
            &query,
            window,
            |picker, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    picker.cursor = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => picker.pick_at_cursor(window, cx),
                _ => {}
            },
        );
        Self {
            name,
            label,
            items: Vec::new(),
            selected: None,
            fallback: String::new(),
            open: false,
            cursor: 0,
            query,
            list: ScrollHandle::new(),
            closed_by: None,
            manage: None,
            mark: None,
            footer: None,
            _typing: typing,
        }
    }

    /// Puts a button beside the search box, saying `hint`, that asks to manage what the list offers.
    pub fn managed(mut self, hint: &'static str) -> Self {
        self.manage = Some(hint);
        self
    }

    /// What there is to choose from and what is chosen now.
    pub fn set(&mut self, items: Vec<Item>, selected: Option<String>, fallback: String, cx: &mut Context<Self>) {
        if self.items != items || self.selected != selected || self.fallback != fallback {
            self.items = items;
            self.selected = selected;
            self.fallback = fallback;
            cx.notify();
        }
    }

    /// The chip's icon and the switch below the list.
    pub fn set_extras(&mut self, mark: Option<(SharedString, Hsla)>, footer: Option<Footer>, cx: &mut Context<Self>) {
        if self.mark != mark || self.footer != footer {
            self.mark = mark;
            self.footer = footer;
            cx.notify();
        }
    }

    /// Opens the list, or closes it when it is open: what its shortcut does.
    pub fn flip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.open {
            true => self.close(window, cx),
            false => self.show(window, cx),
        }
    }

    /// The items the typed text leaves, by label, id, detail or group.
    fn filtered(&self, cx: &Context<Self>) -> Vec<&Item> {
        let needle = self.query.read(cx).value().to_lowercase();
        let holds = |text: &str| text.to_lowercase().contains(&needle);
        self.items
            .iter()
            .filter(|item| {
                holds(&item.label)
                    || holds(&item.id)
                    || item.detail.as_deref().is_some_and(holds)
                    || item.group.as_deref().is_some_and(holds)
            })
            .collect()
    }

    fn toggle(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let at = event.position();
        let same_press = self
            .closed_by
            .take()
            .is_some_and(|press| (press.x - at.x).abs() < px(SAME_PRESS) && (press.y - at.y).abs() < px(SAME_PRESS));
        if self.open || same_press {
            return self.close(window, cx);
        }
        self.show(window, cx);
    }

    /// Opens the list with the search box empty and focused, at what is chosen now.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.query.update(cx, |query, cx| {
            query.set_value("", window, cx);
            if !touch() {
                query.focus(window, cx);
            }
        });
        let chosen = self.selected.as_deref();
        self.cursor = self
            .items
            .iter()
            .position(|item| Some(item.id.as_str()) == chosen)
            .unwrap_or(0);
        self.reveal_cursor(cx);
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.emit(PickerEvent::Closed);
            cx.notify();
        }
    }

    fn pick(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(PickerEvent::Picked(id));
        self.close(window, cx);
    }

    fn pick_at_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at_cursor = self.filtered(cx).get(self.cursor).map(|item| item.id.clone());
        if let Some(id) = at_cursor {
            self.pick(id, window, cx);
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let last = self.filtered(cx).len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(by).min(last);
        self.reveal_cursor(cx);
        cx.notify();
    }

    /// Scrolls the list to the item under the cursor: headings are rows of the list too, so they are counted.
    fn reveal_cursor(&self, cx: &Context<Self>) {
        let shown = self.filtered(cx);
        let headings = (0..=self.cursor.min(shown.len().saturating_sub(1)))
            .filter(|&index| heads_group(&shown, index))
            .count();
        self.list.scroll_to_item(self.cursor + headings);
    }

    fn panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.filtered(cx);
        let mut rows = Vec::with_capacity(shown.len() + 4);
        for (index, item) in shown.iter().enumerate() {
            if let (true, Some(group)) = (heads_group(&shown, index), &item.group) {
                rows.push(heading(group, index == 0));
            }
            rows.push(self.row(index, item, cx));
        }
        if shown.is_empty() {
            rows.push(
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(text_px(14.))
                    .text_color(color::ink_faint())
                    .child(t("prompt.popover.emptyResults"))
                    .into_any_element(),
            );
        }

        let panel = div()
            .overflow_hidden()
            .map(|panel| match slim() {
                true => panel.flex().flex_col().min_h_0().w_full(),
                false => panel
                    .w(px(WIDTH))
                    .rounded(corner_px(10.))
                    .border_1()
                    .border_color(color::edge_strong())
                    .bg(color::overlay())
                    .shadow_lg(),
            })
            .on_mouse_down_out(cx.listener(|picker, event: &MouseDownEvent, window, cx| {
                picker.closed_by = Some(event.position);
                picker.close(window, cx);
            }))
            .capture_action(cx.listener(|picker, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                picker.step(-1, cx);
            }))
            .capture_action(cx.listener(|picker, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                picker.step(1, cx);
            }))
            .capture_action(cx.listener(|picker, _: &Escape, window, cx| {
                cx.stop_propagation();
                picker.close(window, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(px(4.))
                    .border_b_1()
                    .border_color(color::edge())
                    .text_size(text_px(14.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.query).appearance(false)),
                    )
                    .children(self.manage.map(|hint| {
                        let button = div()
                            .id((self.name, 4usize))
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .mr(px(4.))
                            .rounded(corner_px(6.))
                            .cursor_pointer()
                            .hover(|button| button.bg(color::hover()))
                            .child(
                                svg()
                                    .path("icons/sliders-horizontal.svg")
                                    .size(icon_px(16.))
                                    .text_color(color::ink_faint()),
                            )
                            .on_click(cx.listener(|picker, _, window, cx| {
                                picker.close(window, cx);
                                cx.emit(PickerEvent::Manage);
                            }));
                        control::hinted(button, t(hint))
                    })),
            )
            .child(
                div()
                    .id((self.name, 1usize))
                    .when(!slim(), |list| list.max_h(px(288.)))
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.list)
                    .py(px(4.))
                    .children(rows),
            )
            .children(self.footer.as_ref().map(|footer| self.footer_row(footer, cx)));

        motion::rise_in(panel, (self.name, 2usize), motion::POP).into_any_element()
    }

    fn footer_row(&self, footer: &Footer, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = match footer.on {
            true => color::accent(),
            false => color::ink_muted(),
        };
        let row = div()
            .id((self.name, 5usize))
            .flex()
            .items_center()
            .gap(px(8.))
            .mx(px(4.))
            .px(px(9.))
            .py(px(6.))
            .rounded(corner_px(6.))
            .text_size(text_px(13.))
            .text_color(ink)
            .cursor_pointer()
            .hover(|row| row.bg(color::hover()))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PickerEvent::Footer)))
            .child(svg().path(footer.icon).size(icon_px(14.)).text_color(ink))
            .child(div().flex_1().min_w_0().truncate().child(footer.label.clone()))
            .when(footer.on, |row| {
                row.child(svg().path("icons/check.svg").size(icon_px(14.)).text_color(ink))
            });
        div()
            .border_t_1()
            .border_color(color::edge())
            .py(px(4.))
            .child(control::hinted(row, footer.hint.clone()))
    }

    fn row(&self, index: usize, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.selected.as_deref() == Some(item.id.as_str());
        let at_cursor = index == self.cursor;
        let id = item.id.clone();
        let detail = item.detail.clone().map(|detail| {
            div()
                .truncate()
                .text_size(text_px(10.9))
                .text_color(color::ink_faint())
                .child(detail)
        });
        let row = div()
            .id((self.name, index + 16))
            .mx(px(4.))
            .px(px(9.))
            .py(reach(6., 11.))
            .rounded(corner_px(6.))
            .text_size(text_px(13.))
            .cursor_pointer()
            .text_color(match (chosen, at_cursor) {
                (true, _) => color::accent(),
                (false, true) => color::ink(),
                (false, false) => color::ink_muted(),
            })
            .when(at_cursor, |row| row.bg(color::selected()))
            .on_mouse_move(cx.listener(move |picker, _, _, cx| {
                if picker.cursor != index {
                    picker.cursor = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |picker, _, window, cx| picker.pick(id.clone(), window, cx)))
            .child(div().truncate().child(item.label.clone()))
            .children(detail);

        match item.hint.clone() {
            Some(hint) => control::hinted(row, hint).into_any_element(),
            None => row.into_any_element(),
        }
    }
}

/// Whether the item at `index` starts a group: it has one, and the item before it has another.
fn heads_group(shown: &[&Item], index: usize) -> bool {
    let group = shown[index].group.as_ref();
    let before = index.checked_sub(1).and_then(|before| shown[before].group.as_ref());
    group.is_some() && group != before
}

fn heading(group: &str, first: bool) -> AnyElement {
    div()
        .px(px(12.))
        .pt(px(if first { 6. } else { 12. }))
        .pb(px(4.))
        .text_size(text_px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color::ink_faint())
        .child(group.to_string())
        .into_any_element()
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = self.selected.as_deref();
        let said = self
            .items
            .iter()
            .find(|item| Some(item.id.as_str()) == chosen)
            .map_or_else(|| self.fallback.clone(), |item| item.label.clone());
        let chip = div()
            .id(self.name)
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .h(reach(24., 36.))
            .px(px(8.))
            .rounded(corner_px(6.))
            .cursor_pointer()
            .text_size(text_px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color::ink_muted())
            .hover(|chip| chip.bg(color::hover()).text_color(color::ink()))
            .when(self.open, |chip| chip.bg(color::selected()).text_color(color::ink()))
            .on_click(cx.listener(Self::toggle))
            .children(
                self.mark
                    .clone()
                    .map(|(icon, ink)| svg().path(icon).size(icon_px(14.)).flex_shrink_0().text_color(ink)),
            )
            .child(div().max_w(px(160.)).truncate().child(said))
            .child(
                svg()
                    .path("icons/chevron-down.svg")
                    .size(icon_px(12.))
                    .text_color(color::ink_faint()),
            );
        let chip = match self.open {
            true => chip,
            false => control::hinted(chip, SharedString::from(t(self.label))),
        };

        if slim() {
            let panel = self.open.then(|| {
                let sheet = crate::phone::sheet(self.name, self.panel(cx), window);
                deferred(anchored().position(Point::default()).child(sheet)).with_priority(1)
            });
            return div().min_w_0().child(chip).children(panel).into_any_element();
        }
        Popup::new((self.name, 3usize), chip)
            .anchor(Anchor::BottomLeft)
            .offset(px(8.))
            .when(self.open, |popup| popup.content(self.panel(cx)))
            .into_any_element()
    }
}

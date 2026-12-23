//! How the user arranges the sidebar: its width by dragging its edge, the workspaces' order by dragging them, and
//! day headings between conversations.

use std::cmp::Ordering;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, AppContext as _, ClickEvent, Context, Div, DragMoveEvent, FontWeight, Image, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    div,
};
use time::{Date, OffsetDateTime, UtcOffset};

use crate::app::{Shell, WorkspaceEntry};
use crate::design::{color, corner_px, px, text_px, unscaled};
use crate::i18n::t;

pub const WIDTH: f32 = 256.;
const NARROWEST: f32 = 192.;
const WIDEST: f32 = 480.;

/// The sidebar's edge, being dragged.
pub struct ResizeSidebar;

impl Render for ResizeSidebar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::Empty
    }
}

/// A workspace being dragged to another place in the list, drawn under the pointer as its row.
#[derive(Clone)]
pub struct DraggedWorkspace {
    at: usize,
    name: String,
    path: String,
    icon: Option<Arc<Image>>,
}

impl Render for DraggedWorkspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(40.))
            .w(px(224.))
            .pl(px(8.))
            .pr(px(12.))
            .rounded(corner_px(6.))
            .border_1()
            .border_color(color::edge())
            .bg(color::overlay())
            .shadow_lg()
            .opacity(0.95)
            .child(crate::sidebar::tile(&self.name, &self.path, self.icon.as_ref(), 20.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(text_px(14.))
                    .text_color(color::ink())
                    .child(self.name.clone()),
            )
    }
}

pub fn saved_width(saved: Option<f32>) -> f32 {
    saved.map_or(WIDTH, |width| width.clamp(NARROWEST, WIDEST))
}

impl Shell {
    fn resize_sidebar(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let width = unscaled(x).clamp(NARROWEST, WIDEST).round();
        if width != self.sidebar_width {
            self.sidebar_width = width;
            cx.notify();
        }
    }

    fn keep_sidebar_width(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        self.sidebar_width = saved_width(width);
        self.prefs.update(|prefs| prefs.sidebar_width = width);
        cx.notify();
    }

    /// Puts the workspaces in the user's order; those it does not name keep their own order above it.
    pub fn arrange(&mut self) {
        let order = &self.prefs.order;
        self.workspaces
            .sort_by_key(|entry| order.iter().position(|id| *id == entry.info.id).map_or(0, |at| at + 1));
    }

    /// Moves the workspace at `from` to `to`, and keeps the order the list now has.
    fn move_workspace(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.workspaces.len() {
            return;
        }
        let entry = self.workspaces.remove(from);
        self.workspaces.insert(to.min(self.workspaces.len()), entry);
        let order = self.workspaces.iter().map(|entry| entry.info.id.clone()).collect();
        self.prefs.update(|prefs| prefs.order = order);
        cx.notify();
    }

    #[cfg(feature = "snapshot")]
    pub fn stage_dividers(&mut self, cx: &mut Context<Self>) {
        self.prefs.day_dividers = true;
        cx.notify();
    }
}

/// The window follows a drag of the sidebar's edge wherever the pointer goes, and keeps the width where it lands.
pub fn follow_resize(root: Div, cx: &mut Context<Shell>) -> Div {
    root.on_drag_move(cx.listener(|shell, event: &DragMoveEvent<ResizeSidebar>, _, cx| {
        shell.resize_sidebar(event.event.position.x, cx)
    }))
    .on_drop(cx.listener(|shell, _: &ResizeSidebar, _, cx| {
        let width = shell.sidebar_width;
        shell.keep_sidebar_width(Some(width), cx)
    }))
    .on_drag_move(
        cx.listener(|shell, event: &DragMoveEvent<crate::review::ResizePanel>, _, cx| {
            let width = unscaled(event.bounds.right() - event.event.position.x);
            shell.resize_review(width, cx)
        }),
    )
    .on_drop(cx.listener(|shell, _: &crate::review::ResizePanel, _, cx| {
        let width = shell.review_width;
        shell.keep_review_width(Some(width), cx)
    }))
    .on_drag_move(
        cx.listener(|shell, event: &DragMoveEvent<crate::browser::ResizeBrowser>, _, cx| {
            let review = shell.review.as_ref().map_or(0., |_| shell.review_width);
            let width = unscaled(event.bounds.right() - event.event.position.x) - review;
            shell.resize_browser(width, cx)
        }),
    )
    .on_drop(cx.listener(|shell, _: &crate::browser::ResizeBrowser, _, cx| {
        let width = shell.browser_width;
        shell.keep_browser_width(Some(width), cx)
    }))
    .on_drag_move(
        cx.listener(|shell, event: &DragMoveEvent<crate::debug::ResizeDebug>, _, cx| {
            let review = shell.review.as_ref().map_or(0., |_| shell.review_width);
            let browser = if shell.browser_open() { shell.browser_width } else { 0. };
            let width = unscaled(event.bounds.right() - event.event.position.x) - review - browser;
            shell.resize_debug(width, cx)
        }),
    )
    .on_drop(cx.listener(|shell, _: &crate::debug::ResizeDebug, _, cx| {
        let width = shell.debug_width;
        shell.keep_debug_width(Some(width), cx)
    }))
}

/// The sidebar's right edge: drag it to resize, double-click it for the width it started with.
pub fn resize_handle(cx: &mut Context<Shell>) -> impl IntoElement {
    div()
        .id("sidebar-resize")
        .absolute()
        .top_0()
        .right_0()
        .h_full()
        .w(px(5.))
        .cursor_col_resize()
        .on_drag(ResizeSidebar, |_, _, _, cx| cx.new(|_| ResizeSidebar))
        .on_click(cx.listener(|shell, event: &ClickEvent, _, cx| {
            if event.click_count() == 2 {
                shell.keep_sidebar_width(None, cx);
            }
        }))
}

/// Lets a workspace's header be dragged to another place in the list.
pub fn draggable(header: Stateful<Div>, entry: &WorkspaceEntry, at: usize) -> Stateful<Div> {
    let dragged = DraggedWorkspace {
        at,
        name: entry.info.name.clone(),
        path: entry.info.path.clone(),
        icon: entry.icon.clone(),
    };
    header.on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
}

/// Lets a workspace dragged onto the block at `at` take its place; a line shows the side it goes to. `below` is the
/// block's own bottom margin, which the line's width comes out of so nothing shifts.
pub fn drop_target(block: Div, at: usize, below: f32, cx: &mut Context<Shell>) -> Div {
    block
        .drag_over::<DraggedWorkspace>(move |style, dragged, _, _| match dragged.at.cmp(&at) {
            Ordering::Greater => style.border_t_2().mt(px(-2.)).border_color(color::accent()),
            Ordering::Less => style.border_b_2().mb(px(below - 2.)).border_color(color::accent()),
            Ordering::Equal => style,
        })
        .on_drop(cx.listener(move |shell, dragged: &DraggedWorkspace, _, cx| shell.move_workspace(dragged.at, at, cx)))
}

const WEEKDAYS: [&str; 7] = [
    "common.weekday.sunday",
    "common.weekday.monday",
    "common.weekday.tuesday",
    "common.weekday.wednesday",
    "common.weekday.thursday",
    "common.weekday.friday",
    "common.weekday.saturday",
];
const MONTHS: [&str; 12] = [
    "common.month.short.jan",
    "common.month.short.feb",
    "common.month.short.mar",
    "common.month.short.apr",
    "common.month.short.may",
    "common.month.short.jun",
    "common.month.short.jul",
    "common.month.short.aug",
    "common.month.short.sep",
    "common.month.short.oct",
    "common.month.short.nov",
    "common.month.short.dec",
];

fn local_date(ms: i64, offset: UtcOffset) -> Date {
    OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000))
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .to_offset(offset)
        .date()
}

/// Today, Yesterday, a weekday within the past week, else the date, with its year when that is not this one.
fn day_label(day: Date, today: Date) -> String {
    match (today - day).whole_days() {
        ..=0 => t("drift.sidebar.today").to_string(),
        1 => t("drift.sidebar.yesterday").to_string(),
        2..7 => t(WEEKDAYS[usize::from(day.weekday().number_days_from_sunday())]).to_string(),
        _ => {
            let month = t(MONTHS[usize::from(u8::from(day.month())) - 1]);
            match day.year() == today.year() {
                true => format!("{} {month}", day.day()),
                false => format!("{} {month} {}", day.day(), day.year()),
            }
        }
    }
}

/// The headings over a workspace's conversations, newest first: one over each day's first.
pub struct Days {
    offset: UtcOffset,
    today: Date,
    previous: Option<Date>,
}

impl Days {
    pub fn new() -> Self {
        let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
        Self {
            offset,
            today: OffsetDateTime::now_utc().to_offset(offset).date(),
            previous: None,
        }
    }

    /// The heading to put over a conversation last updated at `updated_at`, when it starts a new day.
    pub fn heading(&mut self, updated_at: i64) -> Option<AnyElement> {
        let day = local_date(updated_at, self.offset);
        if self.previous.replace(day) == Some(day) {
            return None;
        }
        let heading = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .pt(px(8.))
            .pb(px(2.))
            .text_size(text_px(10.4))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color::ink_faint())
            .child(div().flex_shrink_0().child(day_label(day, self.today)))
            .child(div().h(px(1.)).flex_1().bg(color::edge()));
        Some(heading.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use time::{Date, Month};

    use super::day_label;

    #[test]
    fn days_read_as_today_yesterday_a_weekday_then_a_date() {
        let day = |year, month, day| Date::from_calendar_date(year, month, day).unwrap();
        let today = day(2026, Month::December, 21);
        assert_eq!(day_label(today, today), "Today");
        assert_eq!(day_label(day(2026, Month::December, 20), today), "Yesterday");
        assert_eq!(day_label(day(2026, Month::December, 16), today), "Wednesday");
        assert_eq!(day_label(day(2026, Month::December, 14), today), "14 Dec");
        assert_eq!(day_label(day(2025, Month::March, 2), today), "2 Mar 2025");
    }
}

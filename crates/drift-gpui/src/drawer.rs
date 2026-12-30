//! The phone's list of conversations: a drawer over the left of the window that follows a finger drawn sideways across
//! the conversation, and goes the rest of the way by itself once let go.

use std::collections::VecDeque;
use std::time::Duration;

use gpui_kit::base::last_horizontal_scroll_claim;
use gpui_kit::{
    AnyElement, App, Context, DispatchPhase, InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels,
    PlatformInput, Point, ScrollDelta, ScrollEvent, ScrollSource, StatefulInteractiveElement as _, Styled as _,
    TouchEvent, TouchId, TouchPhase, Window, black, canvas, div,
};
use web_time::Instant;

use crate::app::Shell;
use crate::design::{Area, color, motion, px, slim, touch, within};

/// The most of the window it takes, and the widest it is.
const SHARE: f32 = 0.86;
const WIDEST: f32 = 340.;
/// How long it takes from one end to the other.
const ACROSS: Duration = Duration::from_millis(240);
/// How far it has to be drawn, as a share of its width, or how fast in widths a second, to go on by itself.
const FAR: f32 = 1. / 3.;
const FAST: f32 = 1.2;
/// How far back the speed of a finger is measured.
const LATELY: Duration = Duration::from_millis(50);

/// What becomes of the touch under way.
#[derive(Default)]
enum Pan {
    #[default]
    Free,
    /// It went the drawer's way, this far at this time, unless something under the finger scrolls sideways for it.
    Offered(Instant, f32),
    Refused,
    /// The drawer follows it; where it was lately, for its speed.
    Held(VecDeque<(Instant, f32)>),
    /// Let go: what is left of its swing moves nothing else.
    Spent,
}

#[derive(Default)]
pub struct Drawer {
    open: bool,
    /// How much of it shows, from 0 to 1.
    at: f32,
    /// Where it set off from by itself, and when.
    going: Option<(f32, Instant)>,
    pan: Pan,
}

impl Drawer {
    pub fn open(&self) -> bool {
        self.open
    }

    pub fn show(&mut self, open: bool) {
        self.go(open, Instant::now());
    }

    /// Whether a step of a scroll can mean anything to it: not once it left the finger under way to the list.
    fn hears(&self, event: &ScrollEvent, first: bool) -> bool {
        let starts = first && event.touch_phase == TouchPhase::Started;
        event.source == ScrollSource::Touch && (starts || !matches!(self.pan, Pan::Refused))
    }

    fn go(&mut self, open: bool, now: Instant) {
        self.open = open;
        self.going = (self.at != self.end()).then_some((self.at, now));
    }

    fn end(&self) -> f32 {
        if self.open { 1. } else { 0. }
    }

    /// Moves it to where it is by now; true while it has further to go.
    fn step(&mut self, now: Instant) -> bool {
        let Some((from, since)) = self.going else {
            return false;
        };
        let end = self.end();
        let lasts = ACROSS.mul_f32((end - from).abs().clamp(0.35, 1.));
        let gone = now.saturating_duration_since(since).as_secs_f32() / lasts.as_secs_f32();
        if gone >= 1. || !motion::enabled() {
            self.at = end;
            self.going = None;
            return false;
        }
        self.at = from + (end - from) * motion::swift(gone);
        true
    }

    /// The finger went `by` widths further.
    fn follow(&mut self, by: f32, now: Instant) {
        self.going = None;
        self.at = (self.at + by).clamp(0., 1.);
        if let Pan::Held(places) = &mut self.pan {
            places.push_back((now, self.at));
            while places.len() > 2 && now.saturating_duration_since(places[0].0) > LATELY {
                places.pop_front();
            }
        }
    }

    /// The finger let go: on it goes, or back.
    fn release(&mut self, now: Instant) {
        let Pan::Held(places) = std::mem::replace(&mut self.pan, Pan::Spent) else {
            return;
        };
        let speed = places.front().map_or(0., |(since, from)| {
            let took = now.saturating_duration_since(*since);
            (self.at - from) / took.as_secs_f32().max(0.001)
        });
        let drawn = if self.open { 1. - self.at } else { self.at };
        let onward = if self.open { -speed } else { speed };
        let turns = onward > FAST || (drawn > FAR && onward > -FAST);
        self.go(self.open != turns, now);
    }
}

fn width(window: &Window) -> Pixels {
    (window.viewport_size().width * SHARE).min(px(WIDEST))
}

/// Ends the swing a finger left behind, which nothing shows: the next touch would only stop it, not press anything.
fn still(window: &mut Window, cx: &mut App) {
    for phase in [TouchPhase::Started, TouchPhase::Cancelled] {
        let touch = TouchEvent {
            id: TouchId(u64::MAX),
            phase,
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::Touch(touch), cx);
    }
}

/// The keyboard would lie over the conversations.
fn put_away_keyboard(window: &mut Window, cx: &mut App) {
    if touch() {
        window.blur(cx);
        window.dismiss_virtual_keyboard();
    }
}

/// A list as it is scrolled now: where it is, and what is at its top.
#[cfg(target_family = "wasm")]
#[derive(PartialEq)]
pub struct List {
    pub area: gpui_kit::Bounds<Pixels>,
    place: (usize, Pixels),
}

impl Shell {
    /// The list a finger at `position` scrolls: the sidebar's, or the conversation with nothing over it.
    #[cfg(target_family = "wasm")]
    pub fn list_at(&self, position: Point<Pixels>, cx: &App) -> Option<List> {
        if !self.drawer_free(cx) {
            return None;
        }
        let list = match self.drawer.open {
            true => List {
                area: self.sidebar_keys.list.bounds(),
                place: (0, self.sidebar_keys.list.offset().y),
            },
            false => {
                let transcript = self.transcript.read(cx);
                let (mut area, top) = (transcript.bounds(), transcript.top(cx));
                area.size.height -= transcript.covered();
                List {
                    area,
                    place: (top.item_ix, top.offset_in_item),
                }
            }
        };
        list.area.contains(&position).then_some(list)
    }

    /// Whether nothing lies over the conversation that a sideways finger could mean instead.
    fn drawer_free(&self, cx: &App) -> bool {
        slim() && self.modal.open.is_none() && !self.covered(cx) && !self.pickers_open(cx)
    }

    fn pan_drawer(&mut self, event: &ScrollEvent, first: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ScrollDelta::Pixels(delta) = event.delta else {
            return;
        };
        if event.source != ScrollSource::Touch {
            return;
        }
        if first && event.touch_phase == TouchPhase::Started {
            crate::host::panned(false);
            self.drawer.pan = Pan::Free;
        }
        let by = delta.x / width(window);
        let now = Instant::now();
        match (&self.drawer.pan, first) {
            // A touch that stops a list still swinging starts without having moved.
            (Pan::Free, true) if delta != Point::default() => {
                let its_way = if self.drawer.open { by < 0. } else { by > 0. };
                self.drawer.pan = match its_way && self.drawer_free(cx) {
                    true => Pan::Offered(now, by),
                    false => Pan::Refused,
                };
                return;
            }
            (Pan::Offered(..), false) => self.hold_drawer(by, now, window, cx),
            // Code and tables keep a sideways step from everyone, moved by it or not; at their end the drawer goes on.
            (Pan::Offered(since, _), true)
                if last_horizontal_scroll_claim().is_some_and(|claim| claim.at() >= *since) =>
            {
                self.drawer.pan = match by > 0. {
                    true => Pan::Offered(now, by),
                    false => Pan::Refused,
                };
                return;
            }
            (Pan::Offered(_, before), true) => {
                self.hold_drawer(before + by, now, window, cx);
                self.let_go_drawer(event.touch_phase, now, window, cx);
            }
            (Pan::Held(_), true) => {
                self.drawer.follow(by, now);
                self.let_go_drawer(event.touch_phase, now, window, cx);
            }
            (Pan::Spent, true) => {}
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The finger that went `by` widths moves the drawer from here on.
    fn hold_drawer(&mut self, by: f32, now: Instant, window: &mut Window, cx: &mut Context<Self>) {
        crate::host::panned(true);
        put_away_keyboard(window, cx);
        self.drawer.pan = Pan::Held(VecDeque::from([(now, self.drawer.at)]));
        self.drawer.follow(by, now);
    }

    fn let_go_drawer(&mut self, phase: TouchPhase, now: Instant, window: &mut Window, cx: &mut Context<Self>) {
        if phase != TouchPhase::Moved {
            self.drawer.release(now);
            window.defer(cx, still);
        }
    }

    /// Hears every finger drawn across the window. It comes first in the window, so what is under the finger is asked
    /// before it.
    pub fn hear_drawer(cx: &Context<Self>) -> AnyElement {
        let shell = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    let first = phase == DispatchPhase::Capture;
                    // Any update has the whole window drawn again, which a list that scrolls does not need.
                    let hears = shell.read_with(cx, |shell, _| shell.drawer.hears(event, first));
                    if !hears.unwrap_or(false) {
                        return;
                    }
                    shell
                        .update(cx, |shell, cx| shell.pan_drawer(event, first, window, cx))
                        .ok();
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    pub fn show_drawer(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if open {
            put_away_keyboard(window, cx);
        }
        self.drawer.show(open);
        cx.notify();
    }

    /// The drawer over the conversation, as far as it is out.
    pub fn render_drawer(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.drawer.step(Instant::now()) {
            window.request_animation_frame();
        }
        crate::host::drawer_moves(match (self.drawer_free(cx), self.drawer.open) {
            (false, _) => 0.,
            (true, true) => -1.,
            (true, false) => 1.,
        });
        let at = self.drawer.at;
        if at <= 0. {
            return None;
        }
        let edges = crate::phone::edges(window);
        let width = width(window);
        let list = within(Area::Sidebar, || crate::sidebar::render(self, cx).into_any_element());
        let panel = div()
            .id("drawer")
            .occlude()
            .absolute()
            .top_0()
            .bottom_0()
            .left(width * (at - 1.))
            .w(width)
            .pt(edges.top)
            .pb(edges.bottom)
            .bg(color::sidebar())
            .shadow_lg()
            .child(list);
        let cover = div()
            .id("drawer-cover")
            .occlude()
            .absolute()
            .inset_0()
            .bg(black().opacity(0.5 * at))
            .on_click(cx.listener(|shell, _, window, cx| shell.show_drawer(false, window, cx)));
        let drawer = div().absolute().inset_0().overflow_hidden().child(cover).child(panel);
        Some(drawer.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws the drawer by `steps` of its width, `apart` milliseconds from each other, and lets go.
    fn drawn(open: bool, steps: &[f32], apart: u64) -> Drawer {
        let mut now = Instant::now();
        let mut drawer = Drawer {
            open,
            at: if open { 1. } else { 0. },
            ..Drawer::default()
        };
        drawer.pan = Pan::Held(VecDeque::from([(now, drawer.at)]));
        for step in steps {
            now += Duration::from_millis(apart);
            drawer.follow(*step, now);
        }
        drawer.release(now);
        drawer
    }

    #[test]
    fn it_opens_when_drawn_far_or_fast_and_else_goes_back() {
        assert!(drawn(false, &[0.1, 0.1, 0.1, 0.1], 200).open);
        assert!(!drawn(false, &[0.1, 0.1], 200).open);
        assert!(drawn(false, &[0.05, 0.08], 16).open);
        assert!(!drawn(false, &[0.4, 0.2, -0.15, -0.15], 30).open);
    }

    #[test]
    fn it_closes_the_same_way() {
        assert!(!drawn(true, &[-0.1, -0.1, -0.1, -0.1], 200).open);
        assert!(drawn(true, &[-0.1, -0.1], 200).open);
        assert!(!drawn(true, &[-0.05, -0.08], 16).open);
    }

    #[test]
    fn it_ends_where_it_was_going() {
        let mut drawer = Drawer::default();
        let now = Instant::now();
        drawer.go(true, now);
        drawer.step(now + Duration::from_millis(60));
        assert!(drawer.at > 0.);
        assert!(!drawer.step(now + ACROSS));
        assert_eq!(drawer.at, 1.);
        drawer.go(true, now);
        assert!(drawer.going.is_none());
    }
}

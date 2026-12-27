//! Scrolling, for every list and page at once: a turn of the wheel glides to its end, and a press of the middle button
//! scrolls toward the pointer until the next press. Both send the window the small exact steps a trackpad would.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{
    App, Context, CursorStyle, ElementId, HitboxBehavior, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, PlatformInput, Point, Render, RenderOnce,
    ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, Stateful, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, canvas, div, prelude::FluentBuilder as _, px, svg,
};
use web_time::Instant;

use crate::design::{color, motion};

/// How far one line of the wheel goes: Windows sends three a notch, which Edge scrolls a hundred points for.
const LINE: f32 = 100. / 3.;
/// An exact step this long is a notch or a page, not a trackpad's.
const NOTCH: f32 = 60.;
/// How long a glide takes, in seconds: one of a notch, and one so far that it has to hurry.
const LONGEST: f32 = 0.2;
const SHORTEST: f32 = 0.1;
/// How far each of those two goes.
const NEAR: f32 = 120.;
const FAR: f32 = 480.;
/// How near the press the pointer rests without scrolling.
const REST: f32 = 12.;
const MARK: f32 = 28.;

thread_local! {
    /// The event being sent is this module's own.
    static OWN: Cell<bool> = const { Cell::new(false) };
    /// The pointer is on something that takes the wheel and the middle button itself.
    static TAKEN: Cell<bool> = const { Cell::new(false) };
    /// What the glide under way scrolls.
    static HELD: Cell<Held> = const { Cell::new(Held::Undecided) };
}

/// A glide goes on scrolling what its first step did, whatever passes under the pointer meanwhile.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Undecided,
    Page,
    Inner,
}

/// Where the middle button was pressed, and where the pointer is now.
struct Anchor {
    at: Point<Pixels>,
    pointer: Point<Pixels>,
    held: bool,
}

/// One way's scrolling to the end of what the wheel was turned, on the curve Chromium scrolls by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Glide {
    /// How far it goes in all, and how far it was sent so far.
    to: f32,
    sent: f32,
    /// How steep it started, which carries on the speed of the glide it took over.
    slope: f32,
    lasts: f32,
    gone: f32,
}

impl Glide {
    fn place(&self) -> f32 {
        if self.gone >= self.lasts {
            return self.to;
        }
        let (first, second) = motion::glide(self.slope);
        self.to * motion::on_curve(first, second, self.gone / self.lasts)
    }

    /// Points a second.
    fn speed(&self) -> f32 {
        if self.gone >= self.lasts {
            return 0.;
        }
        let (first, second) = motion::glide(self.slope);
        motion::steepness(first, second, self.gone / self.lasts) * self.to / self.lasts
    }

    fn turn(&mut self, more: f32) {
        if more == 0. {
            return;
        }
        let (place, speed) = (self.place(), self.speed());
        // Turning back answers at once instead of finishing the way it was going.
        let onward = (self.to - place) * more >= 0. && speed * more >= 0.;
        let (left, speed) = if onward {
            (self.to - place + more, speed)
        } else {
            (more, 0.)
        };
        let hurry = ((left.abs() - NEAR) / (FAR - NEAR)).clamp(0., 1.);
        let lasts = LONGEST + (SHORTEST - LONGEST) * hurry;
        // Going faster than what is left needs, it ends sooner rather than swinging past.
        let lasts = if speed == 0. {
            lasts
        } else {
            lasts.min(2.5 * left / speed)
        };
        *self = Self {
            to: left,
            sent: self.sent - place,
            slope: speed * lasts / left,
            lasts,
            gone: 0.,
        };
    }

    /// What to scroll after `seconds` more, in steps of `grain`, a pixel of the screen, so text stays sharp.
    fn step(&mut self, seconds: f32, grain: f32) -> f32 {
        self.gone += seconds;
        let step = ((self.place() - self.sent) / grain).round() * grain;
        self.sent += step;
        if self.gone >= self.lasts {
            *self = Self::default();
        }
        step
    }

    fn rests(&self) -> bool {
        self.lasts == 0.
    }
}

#[derive(Default)]
pub struct Wheel {
    glide: Point<Glide>,
    /// What the middle button's scroll has not sent yet, less than a point.
    crept: f32,
    /// When the last step was taken, while steps are.
    stepped: Option<Instant>,
    anchor: Option<Anchor>,
}

/// How long since `before`, in whole frames of the screen: when a frame is drawn wavers, when it is shown does not.
fn frames(before: Instant, now: Instant, frame: Option<Duration>) -> Duration {
    let since = now.saturating_duration_since(before);
    match frame.map(|frame| (frame, since.as_secs_f32() / frame.as_secs_f32())) {
        Some((frame, count)) if (0.5..12.).contains(&count) => frame.mul_f32(count.round().max(1.)),
        _ => since.min(Duration::from_millis(50)),
    }
}

/// Points a second for a pointer this far from the press.
fn speed(away: f32) -> f32 {
    match away.abs() <= REST {
        true => 0.,
        false => away.signum() * 0.02 * away.abs().powf(2.),
    }
}

impl Wheel {
    /// Ends a scroll by the middle button; whether there was one.
    pub fn stop(&mut self, cx: &mut Context<Self>) -> bool {
        let stopped = self.anchor.take().is_some();
        if stopped {
            self.glide = Point::default();
            cx.notify();
        }
        stopped
    }

    fn turned(&mut self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.stop(cx) {
            return true;
        }
        if event.source == ScrollSource::Touch || event.modifiers.control || !motion::enabled() {
            return false;
        }
        let (x, y) = match event.delta {
            ScrollDelta::Lines(lines) => (lines.x * LINE, lines.y * LINE),
            ScrollDelta::Pixels(exact) if exact.y.abs() >= px(NOTCH) => (exact.x.into(), exact.y.into()),
            ScrollDelta::Pixels(_) | ScrollDelta::Pages(_) => {
                self.glide = Point::default();
                return false;
            }
        };
        if self.glide.x.rests() && self.glide.y.rests() {
            HELD.set(Held::Undecided);
        }
        self.glide.x.turn(x);
        self.glide.y.turn(y);
        self.start(window, cx);
        true
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.stop(cx) {
            return true;
        }
        if event.button == MouseButton::Middle {
            self.glide = Point::default();
            self.crept = 0.;
            self.anchor = Some(Anchor {
                at: event.position,
                pointer: event.position,
                held: true,
            });
            self.start(window, cx);
            cx.notify();
        }
        false
    }

    /// A press let go of in place goes on scrolling; one that was dragged ends.
    fn released(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) -> bool {
        let Some(anchor) = self.anchor.as_mut().filter(|anchor| anchor.held) else {
            return false;
        };
        if event.button != MouseButton::Middle {
            return false;
        }
        anchor.held = false;
        let dragged = (event.position.y - anchor.at.y).abs() > px(REST);
        dragged && self.stop(cx)
    }

    fn start(&mut self, window: &Window, cx: &Context<Self>) {
        if self.stepped.is_none() {
            self.stepped = Some(Instant::now());
            Self::follow(cx.weak_entity(), window);
        }
    }

    fn follow(this: WeakEntity<Self>, window: &Window) {
        window.on_next_frame(move |window, cx| {
            let (frame, grain) = (window.refresh_interval(cx), 1. / window.scale_factor());
            let at = window.mouse_position();
            let Ok(Some((position, step))) = this.update(cx, |wheel, _| wheel.step(at, frame, grain)) else {
                return;
            };
            if step != Point::default() {
                let event = ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(step.map(px)),
                    ..Default::default()
                };
                OWN.set(true);
                window.dispatch_event(PlatformInput::Scroll(event), cx);
                OWN.set(false);
                if HELD.get() == Held::Undecided {
                    HELD.set(Held::Page);
                }
            }
            Self::follow(this, window);
        });
    }

    /// Where the next step lands and how far it goes; none once everything rests.
    fn step(
        &mut self,
        pointer: Point<Pixels>,
        frame: Option<Duration>,
        grain: f32,
    ) -> Option<(Point<Pixels>, Point<f32>)> {
        let before = self.stepped?;
        let since = frames(before, Instant::now(), frame);
        self.stepped = Some(before + since);
        let seconds = since.as_secs_f32();
        if let Some(anchor) = &self.anchor {
            self.crept -= speed((anchor.pointer.y - anchor.at.y).into()) * seconds;
            let step = (self.crept / grain).trunc() * grain;
            self.crept -= step;
            return Some((anchor.at, Point { x: 0., y: step }));
        }
        if self.glide.x.rests() && self.glide.y.rests() {
            self.stepped = None;
            return None;
        }
        let step = Point {
            x: self.glide.x.step(seconds, grain),
            y: self.glide.y.step(seconds, grain),
        };
        Some((pointer, step))
    }
}

impl Render for Wheel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let listen = canvas(|_, _, _| {}, move |_, (), window, _| listen(&this, window));
        let mark = self.anchor.as_ref().map(|anchor| {
            let arrow = |path| svg().path(path).size(px(12.)).text_color(color::ink_muted());
            div()
                .absolute()
                .left(anchor.at.x - px(MARK / 2.))
                .top(anchor.at.y - px(MARK / 2.))
                .size(px(MARK))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(color::edge_strong())
                .bg(color::overlay())
                .shadow_md()
                .child(arrow("icons/chevron-up.svg"))
                .child(arrow("icons/chevron-down.svg"))
        });
        div()
            .absolute()
            .inset_0()
            .when(mark.is_some(), |cover| cover.cursor(CursorStyle::ResizeUpDown))
            .child(listen.absolute().size_full())
            .children(mark)
    }
}

/// Hears the pointer before anything under it does, unless what is under it takes the wheel itself.
fn listen(this: &WeakEntity<Wheel>, window: &mut Window) {
    fn ask(this: &WeakEntity<Wheel>, cx: &mut App, ask: impl FnOnce(&mut Wheel, &mut Context<Wheel>) -> bool) {
        if TAKEN.take() || OWN.get() {
            return;
        }
        if this.update(cx, ask).unwrap_or(false) {
            cx.stop_propagation();
        }
    }
    let wheel = this.clone();
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if phase.capture() {
            ask(&wheel, cx, |wheel, cx| wheel.turned(event, window, cx));
        }
    });
    let wheel = this.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase.capture() {
            ask(&wheel, cx, |wheel, cx| wheel.pressed(event, window, cx));
        }
    });
    let wheel = this.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase.capture() {
            ask(&wheel, cx, |wheel, cx| wheel.released(event, cx));
        }
    });
    let wheel = this.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase.capture() {
            ask(&wheel, cx, |wheel, _| {
                let anchor = wheel.anchor.as_mut();
                anchor.map(|anchor| anchor.pointer = event.position).is_some()
            });
        }
    });
}

/// Laid over what answers the wheel and the middle button itself: a picture that zooms, a page of a browser.
pub fn taken() -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        |_, hitbox, window, _| {
            let over = hitbox.clone();
            window.on_mouse_event(move |_: &ScrollEvent, phase, window, _| {
                if phase.capture() && over.should_handle_scroll(window) {
                    TAKEN.set(true);
                }
            });
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
                if phase.capture() && event.button == MouseButton::Middle && hitbox.is_hovered(window) {
                    TAKEN.set(true);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

/// Lets a box that scrolls inside a page keep the wheel until it reaches its end.
pub fn inner(element: Stateful<gpui_kit::Div>, scroll: &ScrollHandle) -> Stateful<gpui_kit::Div> {
    crate::spot::boxed(scroll);
    let (handle, watched) = (scroll.clone(), scroll.clone());
    let stood = Rc::new(Cell::new(Point::default()));
    let before = stood.clone();
    let watch = canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            window.on_mouse_event(move |_: &ScrollEvent, phase, _, _| {
                if phase.capture() {
                    stood.set(watched.offset());
                }
            });
        },
    );
    element
        .track_scroll(scroll)
        .on_scroll(move |_, _, cx| {
            // The box has taken the step by now.
            let moved = handle.offset() != before.get();
            match HELD.get() {
                Held::Page if OWN.get() => handle.set_offset(before.get()),
                Held::Inner if OWN.get() => cx.stop_propagation(),
                _ if moved => {
                    HELD.set(Held::Inner);
                    cx.stop_propagation();
                }
                _ => {}
            }
        })
        .child(watch.absolute().size_0())
}

/// [`inner`] for a box whose place nothing else reads.
#[derive(IntoElement)]
pub struct Inner(Stateful<gpui_kit::Div>);

pub fn nested(element: Stateful<gpui_kit::Div>) -> Inner {
    Inner(element)
}

impl RenderOnce for Inner {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.0.interactivity().element_id.clone();
        let scroll = window.use_keyed_state(ElementId::from((id.unwrap_or("inner".into()), "scroll")), cx, |_, _| {
            ScrollHandle::new()
        });
        inner(self.0, scroll.read(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_covers_the_whole_notch_slow_at_both_ends() {
        let mut glide = Glide::default();
        glide.turn(-100.);
        let mut steps = Vec::new();
        while !glide.rests() {
            steps.push(glide.step(1. / 240., 1.));
        }
        assert_eq!(steps.iter().sum::<f32>(), -100.);
        assert!((46..=50).contains(&steps.len()), "{} frames", steps.len());
        let part = |from: usize| steps[from..from + 8].iter().sum::<f32>();
        assert!(
            part(20) < 3. * part(0) && part(20) < 3. * part(steps.len() - 8),
            "{steps:?}"
        );
    }

    #[test]
    fn turned_again_a_glide_keeps_its_speed_and_turned_back_it_answers_at_once() {
        let mut glide = Glide::default();
        glide.turn(-100.);
        let mut went = 0.;
        for _ in 0..24 {
            went += glide.step(1. / 240., 1.);
        }
        let before = glide.speed();
        glide.turn(-100.);
        assert!(
            (glide.speed() - before).abs() < before.abs() * 0.05,
            "{before} {}",
            glide.speed()
        );
        while !glide.rests() {
            let step = glide.step(1. / 240., 1.);
            assert!(step <= 0.);
            went += step;
        }
        assert_eq!(went, -200.);

        glide.turn(-100.);
        glide.step(0.1, 1.);
        glide.turn(100.);
        assert!(glide.step(0.05, 1.) >= 0.);
    }

    #[test]
    fn a_frame_drawn_early_or_late_still_counts_as_one() {
        let (start, frame) = (Instant::now(), Duration::from_micros(4167));
        for wavers in [3000, 4167, 5600] {
            assert_eq!(frames(start, start + Duration::from_micros(wavers), Some(frame)), frame);
        }
        assert_eq!(
            frames(start, start + Duration::from_micros(8300), Some(frame)),
            frame * 2
        );
        assert_eq!(
            frames(start, start + Duration::from_secs(1), Some(frame)),
            Duration::from_millis(50)
        );
    }

    #[test]
    fn the_middle_button_rests_near_the_press_and_speeds_up_away_from_it() {
        assert_eq!(speed(8.), 0.);
        assert!(speed(-50.) < 0. && speed(50.) > 0.);
        assert!(speed(200.) > 4. * speed(90.));
    }
}

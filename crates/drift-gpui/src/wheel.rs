//! Scrolling, for every list and page at once: a turn of the wheel glides to its end, and a press of the middle button
//! scrolls toward the pointer until the next press. Both send the window the small exact steps a trackpad would.

use std::cell::Cell;
use std::time::Duration;

use gpui_kit::{
    App, Context, CursorStyle, HitboxBehavior, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, PlatformInput, Point, Render, ScrollDelta, ScrollEvent,
    ScrollHandle, ScrollSource, Stateful, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, canvas,
    div, prelude::FluentBuilder as _, px, svg,
};
use web_time::Instant;

use crate::design::{color, motion};

/// How far one line of the wheel goes; Windows sends three a notch.
const LINE: f32 = 34.;
/// An exact step this long is a notch or a page, not a trackpad's.
const NOTCH: f32 = 60.;
/// How long a glide takes to cover most of what is left.
const EASE: f32 = 0.055;
/// How near the press the pointer rests without scrolling.
const REST: f32 = 12.;
const MARK: f32 = 28.;

thread_local! {
    /// The event being sent is this module's own.
    static OWN: Cell<bool> = const { Cell::new(false) };
    /// The pointer is on something that takes the wheel and the middle button itself.
    static TAKEN: Cell<bool> = const { Cell::new(false) };
}

/// Where the middle button was pressed, and where the pointer is now.
struct Anchor {
    at: Point<Pixels>,
    pointer: Point<Pixels>,
    held: bool,
}

#[derive(Default)]
pub struct Wheel {
    left: Point<f32>,
    /// When the last step was taken, while steps are.
    stepped: Option<Instant>,
    anchor: Option<Anchor>,
}

/// How much of `left` a step of `seconds` covers, in whole points so text stays sharp.
fn share(left: f32, seconds: f32) -> f32 {
    let part = left * (1. - (-seconds / EASE).exp());
    match part.abs() < 1. {
        true => left.clamp(-1., 1.),
        false => part.round(),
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
            self.left = Point::default();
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
            ScrollDelta::Pixels(_) => {
                self.left = Point::default();
                return false;
            }
        };
        // Turning back answers at once instead of finishing the way it was going.
        let onward = |left: f32, more: f32| if left * more < 0. { more } else { left + more };
        self.left = Point {
            x: onward(self.left.x, x),
            y: onward(self.left.y, y),
        };
        self.start(window, cx);
        true
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.stop(cx) {
            return true;
        }
        if event.button == MouseButton::Middle {
            self.left = Point::default();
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
            let at = window.mouse_position();
            let Ok(Some((position, step))) = this.update(cx, |wheel, _| wheel.step(at)) else {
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
            }
            Self::follow(this, window);
        });
    }

    /// Where the next step lands and how far it goes; none once everything rests.
    fn step(&mut self, pointer: Point<Pixels>) -> Option<(Point<Pixels>, Point<f32>)> {
        let now = Instant::now();
        let since = now - self.stepped?;
        let seconds = since
            .clamp(Duration::from_millis(4), Duration::from_millis(50))
            .as_secs_f32();
        self.stepped = Some(now);
        if let Some(anchor) = &self.anchor {
            self.left.y -= speed((anchor.pointer.y - anchor.at.y).into()) * seconds;
            let step = self.left.y.trunc();
            self.left.y -= step;
            return Some((anchor.at, Point { x: 0., y: step }));
        }
        if self.left == Point::default() {
            self.stepped = None;
            return None;
        }
        let step = self.left.map(|left| share(left, seconds));
        self.left -= step;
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
    let handle = scroll.clone();
    element.track_scroll(scroll).on_scroll(move |event, window, cx| {
        let step = event.delta.pixel_delta(window.line_height()).y;
        // The box has taken the step by now.
        let (before, most) = (-handle.offset().y + step, handle.max_offset().y);
        let room = match step < px(0.) {
            true => before < most - px(1.),
            false => before > px(1.),
        };
        if room {
            cx.stop_propagation();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_covers_the_whole_notch_and_ends() {
        let (mut left, mut went, mut frames) = (-102., 0., 0);
        while left != 0. {
            let step = share(left, 1. / 60.);
            left -= step;
            went += step;
            frames += 1;
        }
        assert_eq!(went, -102.);
        assert!((10..40).contains(&frames), "{frames} frames");
    }

    #[test]
    fn the_middle_button_rests_near_the_press_and_speeds_up_away_from_it() {
        assert_eq!(speed(8.), 0.);
        assert!(speed(-50.) < 0. && speed(50.) > 0.);
        assert!(speed(200.) > 4. * speed(90.));
    }
}

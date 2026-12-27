//! The mark of a turn at work: a small figure, and text after it when the user wants some. While a turn only waits
//! on background work an hourglass takes the figure's place and the text says what it waits on.

use std::f32::consts::{PI, TAU};
use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, Hsla, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Transformation, div, percentage, svg,
};

use crate::design::{color, icon_px, motion, px, shimmer, shimmer_in, text_px};
use crate::i18n::t;
use crate::prefs::{Figure, Pace, Thinking, Tint};

/// Every period below goes into this a whole number of times, so nothing jumps when the clock starts over.
const CLOCK: f32 = 792.;
const BOX: f32 = 16.;

/// `prefs`' figure at work, with its text.
pub fn indicator(id: impl Into<SharedString>, prefs: &Thinking) -> AnyElement {
    let text = prefs.label.then(|| match prefs.text.trim() {
        "" => t("drift.chat.thinking").to_string(),
        own => own.to_string(),
    });
    let prefs = prefs.clone();
    animated(id, prefs.speed, move |time| {
        let ink = tint(prefs.tint, time);
        line(figure(prefs.figure, ink, time), text.as_deref(), &prefs, time)
    })
}

/// `shape` alone, in `prefs`' colour and at its pace.
pub fn sample(id: impl Into<SharedString>, shape: Figure, prefs: &Thinking) -> AnyElement {
    let colour = prefs.tint;
    animated(id, prefs.speed, move |time| figure(shape, tint(colour, time), time))
}

/// An hourglass and `text`, laid out as the indicator is.
pub fn waiting(id: impl Into<SharedString>, prefs: &Thinking, text: String) -> AnyElement {
    let prefs = prefs.clone();
    animated(id, Pace::Normal, move |time| {
        line(hourglass(14., time), Some(&text), &prefs, time)
    })
}

/// The hourglass alone, `size` across.
pub fn waiting_mark(id: impl Into<SharedString>, size: f32) -> AnyElement {
    animated(id, Pace::Normal, move |time| hourglass(size, time))
}

/// It rests, then turns over.
fn hourglass(size: f32, time: f32) -> Div {
    let turned = ((phase(time, 2.4, 0.) - 0.7) / 0.15).clamp(0., 1.);
    let glass = svg()
        .path("icons/hourglass.svg")
        .size(icon_px(size))
        .flex_shrink_0()
        .text_color(color::accent())
        .with_transformation(Transformation::rotate(percentage(motion::swift(turned) / 2.)));
    div().child(glass)
}

/// `frame` drawn at each moment, in seconds at `pace`; only its first when animations are off.
fn animated(id: impl Into<SharedString>, pace: Pace, frame: impl Fn(f32) -> Div + 'static) -> AnyElement {
    if !motion::enabled() {
        return frame(0.).into_any_element();
    }
    let scale = match pace {
        Pace::Slow => 1.6,
        Pace::Normal => 1.,
        Pace::Fast => 0.6,
    };
    let clock = Animation::new(Duration::from_secs_f32(CLOCK * scale)).repeat();
    div()
        .with_animation(id.into(), clock, move |host, passed| host.child(frame(passed * CLOCK)))
        .into_any_element()
}

/// How far through a `period` a piece `late` periods behind is.
fn phase(time: f32, period: f32, late: f32) -> f32 {
    (time / period - late).rem_euclid(1.)
}

/// From 0 to 1 and back over a phase, slow at both ends.
fn wave(phase: f32) -> f32 {
    (1. - (phase * TAU).cos()) / 2.
}

fn tint(tint: Tint, time: f32) -> Hsla {
    let accent = color::accent();
    match tint {
        Tint::Neutral => color::ink_muted(),
        Tint::Accent => accent,
        Tint::Spectrum => Hsla {
            h: (accent.h + phase(time, 6., 0.)).rem_euclid(1.),
            s: accent.s.max(0.5),
            ..accent
        },
    }
}

/// A round piece `size` across, centred on `x`, `y`.
fn piece((x, y): (f32, f32), size: f32, ink: Hsla) -> Div {
    div()
        .absolute()
        .left(px(x - size / 2.))
        .top(px(y - size / 2.))
        .size(px(size))
        .rounded_full()
        .bg(ink)
}

fn figure(figure: Figure, ink: Hsla, time: f32) -> Div {
    let middle = BOX / 2.;
    let pieces: Vec<Div> = match figure {
        Figure::Orbs => (0..3)
            .map(|at| {
                let third = at as f32 / 3.;
                let angle = (phase(time, 1.8, 0.) + third) * TAU;
                let small = wave(phase(time, 1.2, -third));
                let at = (middle + angle.sin() * 4.8, middle - angle.cos() * 4.8);
                piece(at, 5.12 * (1. - 0.45 * small), ink.opacity(1. - 0.5 * small))
            })
            .collect(),
        Figure::Float => (0..5)
            .map(|at| {
                let at = at as f32;
                let risen = phase(time, 2.2, at * 0.2);
                let shown = match risen < 0.25 {
                    true => risen / 0.25,
                    false => (1. - risen) / 0.75,
                };
                let x = 1.6 + at * 3.2 + (at - 2.) * 1.28 * risen;
                let y = BOX - 1.6 - 15.2 * motion::swift(risen);
                piece((x, y), 3.2 * (1. - 0.5 * risen), ink.opacity(0.9 * shown))
            })
            .collect(),
        Figure::Dots => (0..3)
            .map(|at| {
                let at = at as f32;
                let hop = phase(time, 1.1, at * 0.15 / 1.1);
                let up = if hop < 0.6 { (hop / 0.6 * PI).sin() } else { 0. };
                piece(
                    (2.08 + at * 5.9, middle - 3.52 * up),
                    4.16,
                    ink.opacity(0.45 + 0.55 * up),
                )
            })
            .collect(),
        Figure::Pulse => {
            let full = wave(phase(time, 1.6, 0.));
            let size = 7.04 * (0.7 + 0.3 * full);
            let halo = piece((middle, middle), size + 9.6 * full, ink.opacity(0.45 * (1. - full)));
            vec![halo, piece((middle, middle), size, ink)]
        }
    };
    div().relative().flex_shrink_0().size(px(BOX)).children(pieces)
}

fn line(figure: Div, text: Option<&str>, prefs: &Thinking, time: f32) -> Div {
    let line = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(px(BOX))
        .text_size(text_px(13.))
        .child(figure);
    let Some(text) = text else { return line };
    let tinted = tint(prefs.tint, time);
    let plain = prefs.tint == Tint::Neutral;
    let words = match (prefs.shimmer, plain) {
        (true, true) => shimmer(div(), "words", text),
        (true, false) => shimmer_in(div(), "words", text, tinted),
        (false, true) => div()
            .text_color(color::ink_faint())
            .child(text.to_string())
            .into_any_element(),
        (false, false) => div()
            .text_color(color::ink_faint().blend(tinted.opacity(0.7)))
            .child(text.to_string())
            .into_any_element(),
    };
    line.child(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_period_divides_the_clock() {
        for period in [1.1f64, 1.2, 1.6, 1.8, 2.2, 2.4, 6.] {
            let turns = f64::from(CLOCK) / period;
            assert!((turns - turns.round()).abs() < 1e-9, "{period}");
        }
    }
}

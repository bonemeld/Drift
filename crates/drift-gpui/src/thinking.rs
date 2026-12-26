//! The mark of a turn at work: a small figure, and text after it when the user wants some. While a turn only waits
//! on background work an hourglass takes the figure's place and the text says what it waits on.

use std::f32::consts::{PI, TAU};
use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, Hsla, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, StyledText, Transformation, div, percentage, svg,
};

use crate::design::{color, icon_px, motion, px, text_px};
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
        let turned = ((phase(time, 2.4, 0.) - 0.7) / 0.15).clamp(0., 1.);
        let hourglass = svg()
            .path("icons/hourglass.svg")
            .size(icon_px(14.))
            .flex_shrink_0()
            .text_color(color::accent())
            .with_transformation(Transformation::rotate(percentage(motion::swift(turned) / 2.)));
        line(div().child(hourglass), Some(&text), &prefs, time)
    })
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
    let (rest, peak) = match prefs.tint {
        Tint::Neutral => (color::ink_faint(), color::ink()),
        _ => (color::ink_faint().blend(tinted.opacity(0.7)), color::ink()),
    };
    if !prefs.shimmer {
        return line.child(div().text_color(rest).child(text.to_string()));
    }
    let shades = sweep(text, phase(time, 1.8, 0.)).map(|(at, light)| {
        let shade = gpui_kit::HighlightStyle {
            color: Some(rest.blend(peak.opacity(light))),
            ..Default::default()
        };
        (at, shade)
    });
    let text = StyledText::new(text.to_string()).with_highlights(shades.collect::<Vec<_>>());
    line.child(div().text_color(rest).child(text))
}

/// Each character's bytes and how much light is on it, from 0 to 1, with a band of it `passed` of the way across.
fn sweep(text: &str, passed: f32) -> impl Iterator<Item = (std::ops::Range<usize>, f32)> {
    const REACH: f32 = 5.;
    let last = text.chars().count().saturating_sub(1) as f32;
    let middle = passed * (last + 2. * REACH) - REACH;
    text.char_indices().enumerate().map(move |(nth, (at, character))| {
        let light = 1. - ((nth as f32 - middle).abs() / REACH).min(1.);
        (at..at + character.len_utf8(), light)
    })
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

    #[test]
    fn the_light_crosses_whole_characters() {
        let lit: Vec<_> = sweep("añb", 0.5).collect();
        assert_eq!(
            lit.iter().map(|(at, _)| at.clone()).collect::<Vec<_>>(),
            [0..1, 1..3, 3..4]
        );
        assert!(lit[1].1 > lit[0].1 && lit[1].1 > lit[2].1);
        assert!(sweep("abc", 0.).all(|(_, light)| light == 0.));
    }
}

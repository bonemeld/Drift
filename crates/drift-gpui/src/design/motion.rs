//! Motion: every movement in the window takes one of these few durations and one curve, so things that appear,
//! change and leave feel like parts of one app. A user who turned animations off in Windows gets none.

use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, ElementId, Hsla, IntoElement, ParentElement as _, Rgba,
    SpringAnimation, SpringConfig, SpringPlayback, Styled, Transformation, div, ease_in_out, percentage,
    pulsating_between, relative, svg,
};

use super::{icon_px, px};

/// Content arriving in place: a row, a card, a notice.
pub const ENTER: Duration = Duration::from_millis(220);
/// Something opening over the rest: a list, a menu.
pub const POP: Duration = Duration::from_millis(130);
/// One breath of something at work.
pub const BREATH: Duration = Duration::from_millis(1400);
/// How far something that opens rises into its place.
const RISE: f32 = 8.;
/// What switches between two looks: there in about a fifth of a second, without swinging past.
const SWITCH: SpringConfig = SpringConfig::new(900., 60., 1.);
/// The longest a switch takes to come to rest.
pub const SWITCHED: Duration = Duration::from_millis(400);
/// One crossing of the bar that says something is loading.
const SLIDE: Duration = Duration::from_millis(1100);
/// One turn of a subagent's orbit.
pub const ORBIT: Duration = Duration::from_millis(1600);

/// Fast out, gentle landing: the web app's `cubic-bezier(0.2, 0.7, 0.3, 1)`, solved for time.
pub fn swift(time: f32) -> f32 {
    bezier(0.2, 0.7, 0.3, 1.0, time)
}

/// Slow off the mark, quick across: how a whole pane moves away.
pub fn sweep(time: f32) -> f32 {
    bezier(0.52, 0.08, 0.25, 1.0, time)
}

/// The curve through `(x1, y1)` and `(x2, y2)` at `time`.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, time: f32) -> f32 {
    along(y1, y2, bezier_at(x1, x2, time))
}

/// How steep that curve is at `time`: its speed, as a share of going at one pace.
pub fn steepness((x1, y1): (f32, f32), (x2, y2): (f32, f32), time: f32) -> f32 {
    let t = bezier_at(x1, x2, time);
    let slope = |a: f32, b: f32| {
        let u = 1.0 - t;
        3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    slope(y1, y2) / slope(x1, x2).max(1e-4)
}

/// Slow at both ends, but starting as steep as `slope` says: how a browser glides, and goes on gliding when turned more.
pub fn glide(slope: f32) -> ((f32, f32), (f32, f32)) {
    ((0.42, 0.42 * slope), (0.58, 1.0))
}

pub fn on_curve((x1, y1): (f32, f32), (x2, y2): (f32, f32), time: f32) -> f32 {
    bezier(x1, y1, x2, y2, time)
}

fn along(a: f32, b: f32, t: f32) -> f32 {
    let u = 1.0 - t;
    3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
}

/// Where along the curve `time` is, found by bisection on its x.
fn bezier_at(x1: f32, x2: f32, time: f32) -> f32 {
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..16 {
        let middle = (low + high) / 2.0;
        if along(x1, x2, middle) < time {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) / 2.0
}

/// Whether Windows is set to show animations; without them everything lands at once.
pub fn enabled() -> bool {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        static SHOWN: OnceLock<bool> = OnceLock::new();
        *SHOWN.get_or_init(client_area_animation)
    }
    #[cfg(not(windows))]
    true
}

#[cfg(windows)]
fn client_area_animation() -> bool {
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut core::ffi::c_void, flags: u32) -> i32;
    }
    let mut shown: i32 = 1;
    // SAFETY: the action writes one BOOL through the pointer, which is valid for it.
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut shown).cast(), 0) };
    read == 0 || shown != 0
}

/// `element` fading in over `duration`; at once when animations are off.
pub fn fade_in<E>(element: E, id: impl Into<ElementId>, duration: Duration) -> impl IntoElement
where
    E: IntoElement + Styled + 'static,
{
    let duration = if enabled() { duration } else { Duration::from_millis(1) };
    element.with_animation(id, Animation::new(duration).with_easing(swift), |element, delta| {
        element.opacity(delta)
    })
}

/// `element` there only once it has been wanted for `wait`, so that a short wait shows nothing.
pub fn after<E>(element: E, id: impl Into<ElementId>, wait: Duration) -> impl IntoElement
where
    E: IntoElement + Styled + 'static,
{
    let whole = wait + POP;
    let hidden = wait.as_secs_f32() / whole.as_secs_f32();
    element.with_animation(id, Animation::new(whole), move |element, at| {
        element.opacity(((at - hidden) / (1. - hidden)).clamp(0., 1.))
    })
}

/// A bar `share` as wide as its track sliding across it over and over; it breathes in place when animations are off.
pub fn sliding(bar: Div, id: impl Into<ElementId>, share: f32) -> AnyElement {
    let bar = bar.absolute().top_0().h_full().w(relative(share));
    if !enabled() {
        return bar.left_0().into_any_element();
    }
    let slide = Animation::new(SLIDE).repeat().with_easing(ease_in_out);
    bar.with_animation(id, slide, move |bar, at| bar.left(relative(at * (1. + share) - share)))
        .into_any_element()
}

/// `element` fading in while it rises the last few pixels to its place; it moves nothing around it.
pub fn rise_in<E>(element: E, id: impl Into<ElementId>, duration: Duration) -> impl IntoElement
where
    E: IntoElement + Styled + 'static,
{
    let duration = if enabled() { duration } else { Duration::from_millis(1) };
    element.with_animation(id, Animation::new(duration).with_easing(swift), |element, delta| {
        element.relative().top(px(RISE * (1. - delta))).opacity(delta)
    })
}

/// A dialog coming down the last few pixels to its place, inside a cover that fades in; it keeps its own `top`.
pub fn settle_in<E>(element: E, id: impl Into<ElementId>, duration: Duration) -> impl IntoElement
where
    E: IntoElement + Styled + 'static,
{
    let duration = if enabled() { duration } else { Duration::from_millis(1) };
    element.with_animation(id, Animation::new(duration).with_easing(swift), |element, delta| {
        element.mt(px(2. * RISE * (delta - 1.)))
    })
}

/// `element` drawn by `look` between its off look at 0 and its on look at 1, moving when `on` changes and still when
/// first drawn, unless it is to come `from` the other.
pub fn switch<E>(
    element: E,
    id: impl Into<ElementId>,
    (from, on): (Option<bool>, bool),
    look: impl FnOnce(E, f32) -> E + 'static,
) -> impl IntoElement
where
    E: IntoElement + 'static,
{
    let place = |on: bool| if on { 1.0_f32 } else { 0. };
    let spring = SpringAnimation::new(SWITCH)
        .to(place(on))
        .with_epsilon(0.004)
        .playback(match enabled() {
            true => SpringPlayback::Running,
            false => SpringPlayback::Completed,
        });
    let spring = match from {
        Some(from) => spring.from(place(from)),
        None => spring,
    };
    element.with_spring(id, spring, |element, at| look(element, at.clamp(0., 1.)))
}

/// The colour `at` of the way from `off` to `on`.
pub fn mix(off: Hsla, on: Hsla, at: f32) -> Hsla {
    let (off, on) = (Rgba::from(off), Rgba::from(on));
    let between = |off: f32, on: f32| off + (on - off) * at;
    Hsla::from(Rgba {
        r: between(off.r, on.r),
        g: between(off.g, on.g),
        b: between(off.b, on.b),
        a: between(off.a, on.a),
    })
}

/// The arrow of something that folds, turning down as it opens; what holds it has an id of its own.
pub fn chevron(open: bool, size: f32, ink: Hsla) -> impl IntoElement {
    let arrow = svg()
        .path("icons/chevron-right.svg")
        .size(icon_px(size))
        .flex_shrink_0()
        .text_color(ink);
    switch(arrow, "chevron", (None, open), |arrow, at| {
        arrow.with_transformation(Transformation::rotate(percentage(at / 4.)))
    })
}

/// `element` breathing between dim and full while something is at work; steady when animations are off.
pub fn breathe<E>(element: E, id: impl Into<ElementId>) -> impl IntoElement
where
    E: IntoElement + Styled + 'static,
{
    let animation = match enabled() {
        true => Animation::new(BREATH)
            .repeat()
            .with_easing(pulsating_between(0.35, 1.0)),
        false => Animation::new(BREATH).with_easing(|_| 1.0),
    };
    element.with_animation(id, animation, |element, delta| element.opacity(delta))
}

/// Three dots a third of a turn apart, `turn` of the way round, each fainter than the one it leads.
fn orbit_frame(dot: Hsla, turn: f32) -> Div {
    const BOX: f32 = 17.6;
    const DOT: f32 = 4.48;
    const RADIUS: f32 = 5.12;
    let dots = (0..3).map(move |at| {
        let angle = (turn + at as f32 / 3.) * std::f32::consts::TAU;
        let (x, y) = (angle.sin() * RADIUS, -angle.cos() * RADIUS);
        div()
            .absolute()
            .left(px((BOX - DOT) / 2. + x))
            .top(px((BOX - DOT) / 2. + y))
            .size(px(DOT))
            .rounded_full()
            .bg(dot.opacity(1. - at as f32 * 0.28))
    });
    div().relative().flex_shrink_0().size(px(BOX)).children(dots)
}

/// A subagent's mark: three dots circling while it works, at rest once it stops; still when animations are off.
pub fn orbit(id: impl Into<ElementId>, dot: Hsla, circling: bool) -> AnyElement {
    if !circling || !enabled() {
        return orbit_frame(dot, 0.).into_any_element();
    }
    orbit_frame(dot, 0.)
        .with_animation(id, Animation::new(ORBIT).repeat(), move |_, turn| {
            orbit_frame(dot, turn)
        })
        .into_any_element()
}

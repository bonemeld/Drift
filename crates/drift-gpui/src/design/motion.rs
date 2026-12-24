//! Motion: every movement in the window takes one of these few durations and one curve, so things that appear,
//! change and leave feel like parts of one app. A user who turned animations off in Windows gets none.

use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, ElementId, Hsla, IntoElement, ParentElement as _, Styled, div,
    pulsating_between,
};

use super::px;

/// Content arriving in place: a row, a card, a notice.
pub const ENTER: Duration = Duration::from_millis(220);
/// Something opening over the rest: a list, a menu.
pub const POP: Duration = Duration::from_millis(130);
/// One breath of something at work.
pub const BREATH: Duration = Duration::from_millis(1400);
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

/// The curve through `(x1, y1)` and `(x2, y2)` at `time`, found by bisection on its x.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, time: f32) -> f32 {
    let at = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..16 {
        let middle = (low + high) / 2.0;
        if at(x1, x2, middle) < time {
            low = middle;
        } else {
            high = middle;
        }
    }
    at(y1, y2, (low + high) / 2.0)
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

/// `element` breathing between dim and full while something is at work; steady when animations are off.
pub fn breathe<E>(element: E, id: impl Into<ElementId>) -> impl IntoElement
where
    E: IntoElement + Styled + 'static,
{
    let animation = match enabled() {
        true => Animation::new(BREATH)
            .repeat()
            .with_easing(pulsating_between(0.45, 1.0)),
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

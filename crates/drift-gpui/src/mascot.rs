//! Drift's jellyfish in the accent, swimming where there is nothing else to look at: an empty conversation, and the
//! splash. Only the picture moves, in what is already drawn, so nothing else is drawn again.

use std::time::Duration;

use gpui_kit::{
    IntoElement, ParentElement as _, Styled as _, TimedTransformation, Transformation, div, point,
    prelude::FluentBuilder as _, size, svg,
};
use serde::{Deserialize, Serialize};

use crate::design::{color, motion, px};

pub const LOGO: &str = "logo.svg";
const SIDE: f32 = 68.;
/// As often as it is drawn anew, on however fast a screen.
const FRAMES: f32 = 60.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Swim {
    #[default]
    Bounce,
    Float,
    Pulse,
    Still,
}

impl Swim {
    /// How long one way takes, in milliseconds, and the two ends of it.
    fn strokes(self) -> Option<(u64, Transformation, Transformation)> {
        let pose = |up: f32, degrees: f32, wide: f32, tall: f32| {
            Transformation::translate(point(px(0.), px(up)))
                .with_rotation(gpui_kit::radians(degrees.to_radians()))
                .with_scaling(size(wide, tall))
        };
        match self {
            Self::Bounce => Some((900, pose(2., -1., 0.975, 1.025), pose(-5., 1., 1.025, 0.975))),
            Self::Float => Some((1700, pose(3., -2., 1., 1.), pose(-7., 2., 1., 1.))),
            Self::Pulse => Some((
                1200,
                pose(0., 0., 0.94, 0.94).with_alpha(0.72),
                pose(0., 0., 1.04, 1.04),
            )),
            Self::Still => None,
        }
    }
}

pub fn mascot(swim: Swim) -> impl IntoElement {
    let strokes = swim.strokes().filter(|_| motion::enabled());
    let glow = div()
        .absolute()
        .left(px(SIDE * 0.25))
        .top(px(SIDE * 0.35))
        .size(px(SIDE * 0.5))
        .rounded_full()
        .shadow(vec![gpui_kit::BoxShadow {
            color: color::accent().opacity(0.16),
            offset: point(px(0.), px(11.)),
            blur_radius: px(22.),
            spread_radius: px(2.),
            inset: false,
        }]);
    let logo =
        svg()
            .path(LOGO)
            .size(px(SIDE))
            .text_color(color::accent())
            .when_some(strokes, |logo, (long, from, to)| {
                logo.with_timed_transformation(
                    TimedTransformation::new(Duration::from_millis(long))
                        .from(from)
                        .to(to)
                        .with_easing(gpui_kit::Easing::EaseInOut)
                        .alternate()
                        .with_max_fps(FRAMES),
                )
            });
    div().relative().flex_shrink_0().size(px(SIDE)).child(glow).child(logo)
}

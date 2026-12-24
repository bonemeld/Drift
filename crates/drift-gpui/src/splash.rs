//! The splash: the mascot over the window until the first read is in, then out of the way as the user chose. It takes
//! no clicks, so what is under it works from the start.

use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Background, Bounds, Context, Div, FontWeight, IntoElement,
    ParentElement as _, PathBuilder, Pixels, Styled as _, Task, Window, canvas, div, linear_color_stop,
    linear_gradient, point, prelude::FluentBuilder as _,
};
use serde::{Deserialize, Serialize};

use crate::app::Shell;
use crate::design::{color, motion, px, text_px};
use crate::i18n::t;
use crate::mascot::{Swim, mascot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Exit {
    Wave,
    #[default]
    Fade,
    Lift,
}

impl Exit {
    fn duration(self) -> Duration {
        Duration::from_millis(match self {
            Self::Wave => 560,
            Self::Fade => 260,
            Self::Lift => 480,
        })
    }
}

/// How the user has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Splash {
    pub on: bool,
    pub mascot: Swim,
    pub exit: Exit,
    /// The longest it may stay, in milliseconds.
    pub longest: u64,
    /// Its own face; empty is the interface's.
    pub font: String,
}

impl Default for Splash {
    fn default() -> Self {
        Self {
            on: true,
            mascot: Swim::default(),
            exit: Exit::default(),
            longest: 3200,
            font: String::new(),
        }
    }
}

/// The splash while it is up.
pub struct Shown {
    leaving: bool,
    _until: Task<()>,
}

impl Shell {
    pub fn show_splash(&mut self, cx: &mut Context<Self>) {
        let longest = Duration::from_millis(self.prefs.splash.longest);
        self.splash = Some(Shown {
            leaving: false,
            _until: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(longest).await;
                this.update(cx, Self::leave_splash).ok();
            }),
        });
    }

    pub fn leave_splash(&mut self, cx: &mut Context<Self>) {
        if self.splash.as_ref().is_none_or(|splash| splash.leaving) {
            return;
        }
        cx.notify();
        if !motion::enabled() {
            self.splash = None;
            return;
        }
        let gone = self.prefs.splash.exit.duration();
        self.splash = Some(Shown {
            leaving: true,
            _until: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(gone).await;
                this.update(cx, |this, cx| {
                    this.splash = None;
                    cx.notify();
                })
                .ok();
            }),
        });
    }

    pub fn render_splash(&self, window: &Window) -> Option<AnyElement> {
        let splash = self.splash.as_ref()?;
        let look = self.prefs.splash.clone();
        let cover = div().absolute().inset_0();
        if !splash.leaving {
            return Some(
                cover
                    .bg(water())
                    .child(scene(&look, 1., "startup.workspaces"))
                    .into_any_element(),
            );
        }
        let tall = window.viewport_size().height;
        let leave = Animation::new(look.exit.duration());
        let left = cover.with_animation("splash", leave, move |cover, time| {
            let passed = motion::swift(time);
            let scene = scene(&look, 1. - (passed * 2.).min(1.), "startup.ready");
            match look.exit {
                Exit::Fade => cover.bg(water()).opacity(1. - passed).child(scene),
                Exit::Lift => {
                    let up = tall * motion::sweep(time);
                    cover.top(-up).bottom(up).bg(water()).child(scene)
                }
                Exit::Wave => cover.child(waves(time)).child(scene),
            }
        });
        Some(left.into_any_element())
    }
}

/// The backdrop, a little lighter at its top.
fn water() -> Background {
    let light = color::bg().blend(color::surface().opacity(0.16));
    linear_gradient(160., linear_color_stop(light, 0.), linear_color_stop(color::bg(), 0.76))
}

fn scene(look: &Splash, solid: f32, status: &'static str) -> Div {
    let name = "DRIFT".chars().map(|letter| div().child(letter.to_string()));
    div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(18.))
        .opacity(solid)
        .when(!look.font.is_empty(), |scene| scene.font_family(look.font.clone()))
        .child(mascot(look.mascot))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(7.))
                .child(
                    div()
                        .flex()
                        .gap(px(5.))
                        .text_size(text_px(10.9))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::ink_muted())
                        .children(name),
                )
                .child(
                    div()
                        .text_size(text_px(12.))
                        .text_color(color::ink_faint())
                        .child(t(status)),
                ),
        )
}

/// The heights of a wave's crests from left to right, as parts of its own height.
const BACK: [f32; 10] = [0.29, 0.36, 0.21, 0.34, 0.19, 0.33, 0.22, 0.37, 0.2, 0.31];
const MIDDLE: [f32; 10] = [0.33, 0.22, 0.38, 0.25, 0.4, 0.23, 0.35, 0.21, 0.37, 0.27];
const FRONT: [f32; 10] = [0.26, 0.39, 0.24, 0.36, 0.2, 0.37, 0.25, 0.4, 0.23, 0.34];
const CREST: f32 = 124.;

/// The water drawn up off the window, three waves along its edge.
fn waves(time: f32) -> impl IntoElement {
    let passed = motion::sweep(time);
    let solid = match time {
        ..0.12 => 0.42 * time / 0.12,
        ..0.7 => 0.42 - 0.12 * (time - 0.12) / 0.58,
        _ => 0.3 * (1. - time) / 0.3,
    };
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let edge = bounds.size.height * (1. - passed);
            let dips = [0., 0.04, 0., 0.03, 0., 0.04, 0., 0.03, 0.];
            fill((bounds, edge), &dips.map(|dip| 1. - dip), Side::Above, water(), window);
            let accent = color::accent();
            for (crests, down, shift, tone) in [
                (BACK, 0., 0.04, 0.22),
                (MIDDLE, 13., -0.03, 0.3),
                (FRONT, 27., 0.02, 0.28),
            ] {
                let top = bounds.origin.y + (bounds.size.height + px(CREST)) * (1. - passed) - px(CREST) + px(down);
                let wide = Bounds {
                    origin: point(bounds.origin.x + bounds.size.width * (shift * passed - 0.08), top),
                    size: gpui_kit::size(bounds.size.width * 1.16, px(CREST)),
                };
                let ink = linear_gradient(
                    180.,
                    linear_color_stop(accent.opacity(tone * solid * 2.), 0.2),
                    linear_color_stop(accent.opacity(0.), 0.9),
                );
                fill((wide, px(CREST)), &crests, Side::Below, ink, window);
            }
        },
    )
    .absolute()
    .size_full()
}

/// Which side of its edge a shape is on.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Above,
    Below,
}

/// Fills `bounds` on one side of an edge through `points`, parts of `tall`, evenly from left to right.
fn fill((bounds, tall): (Bounds<Pixels>, Pixels), points: &[f32], side: Side, ink: Background, window: &mut Window) {
    let mut path = PathBuilder::fill();
    let last = (points.len() - 1) as f32;
    let closed = match side {
        Side::Above => bounds.origin.y,
        Side::Below => bounds.origin.y + tall,
    };
    path.move_to(point(bounds.origin.x, closed));
    for (at, part) in points.iter().enumerate() {
        let along = bounds.size.width * (at as f32 / last);
        path.line_to(point(bounds.origin.x + along, bounds.origin.y + tall * *part));
    }
    path.line_to(point(bounds.origin.x + bounds.size.width, closed));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, ink);
    }
}

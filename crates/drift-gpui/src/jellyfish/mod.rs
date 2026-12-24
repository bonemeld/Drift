//! The jellyfish on the About page: it swims, blinks, and looks at the pointer.

mod raster;
mod shape;

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    Bounds, Context, Entity, Hsla, InteractiveElement as _, IntoElement, MouseMoveEvent, ParentElement as _, Pixels,
    Render, RenderImage, Rgba, StatefulInteractiveElement as _, Styled as _, Task, Window, canvas, div, img,
};
use web_time::Instant;

use crate::design::{color, motion, px};
use shape::Moment;

const FRAME: Duration = Duration::from_millis(16);
/// How often it looks whether the window is in front again.
const RESTING: Duration = Duration::from_millis(300);
const SIDE: f32 = 128.;
/// The most pixels to a point it is drawn with.
const SHARPEST: f32 = 2.;
/// How much of the way to the pointer it goes with each frame.
const FOLLOWS: f32 = 0.08;

pub struct Jellyfish {
    picture: Option<Arc<RenderImage>>,
    /// Where the pointer is over it, from -1 to 1 each way, and how far it has followed.
    pointer: [f32; 2],
    followed: [f32; 2],
    bounds: Bounds<Pixels>,
    /// How long it has swum, in seconds.
    time: f32,
    last: Option<Instant>,
    _swim: Task<()>,
}

impl Jellyfish {
    pub fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        let swim = cx.spawn_in(window, async move |this, cx| {
            loop {
                let began = Instant::now();
                let Ok(moment) = this.update_in(cx, |this, window, _| this.next(window)) else {
                    return;
                };
                let Some(moment) = moment else {
                    cx.background_executor().timer(RESTING).await;
                    continue;
                };
                let drawn = cx.background_executor().spawn(async move { shape::draw(&moment) });
                let bytes = drawn.await;
                if this.update(cx, |this, cx| this.show(bytes, moment.pixels, cx)).is_err() || !motion::enabled() {
                    return;
                }
                // Where drawing it is slow, as on a phone's page, the rest gets as much time as it does.
                let took = began.elapsed();
                cx.background_executor()
                    .timer(FRAME.saturating_sub(took).max(took))
                    .await;
            }
        });
        Self {
            picture: None,
            pointer: [0.; 2],
            followed: [0.; 2],
            bounds: Bounds::default(),
            time: 0.,
            last: None,
            _swim: swim,
        }
    }

    /// What to draw next; none while the window is behind others, once there is something to see.
    fn next(&mut self, window: &Window) -> Option<Moment> {
        if self.picture.is_some() && !window.is_window_active() {
            return None;
        }
        let now = Instant::now();
        let passed = self.last.map_or(FRAME, |last| (now - last).min(RESTING));
        self.last = Some(now);
        self.time += passed.as_secs_f32();
        for (followed, pointer) in self.followed.iter_mut().zip(self.pointer) {
            *followed += (pointer - *followed) * FOLLOWS;
        }
        let side = f32::from(px(SIDE)) * window.scale_factor().min(SHARPEST);
        Some(Moment {
            time: self.time,
            pointer: self.followed,
            accent: linear(color::accent()),
            pixels: side.round() as usize,
        })
    }

    fn show(&mut self, bytes: Vec<u8>, pixels: usize, cx: &mut Context<Self>) {
        let side = pixels as u32;
        let Some(picture) = image::RgbaImage::from_raw(side, side, bytes) else {
            return;
        };
        let picture = Arc::new(RenderImage::new(vec![image::Frame::new(picture)]));
        if let Some(old) = self.picture.replace(picture) {
            cx.defer(move |cx| cx.drop_image(old, None));
        }
        cx.notify();
    }

    fn look(&mut self, event: &MouseMoveEvent) {
        let (within, size) = (event.position - self.bounds.origin, self.bounds.size);
        self.pointer = [within.x / size.width * 2. - 1., 1. - within.y / size.height * 2.];
    }
}

/// A colour as light adds up, which is how it is mixed.
fn linear(tone: Hsla) -> [f32; 3] {
    let tone = Rgba::from(tone);
    [tone.r, tone.g, tone.b].map(|part| match part <= 0.040_45 {
        true => part / 12.92,
        false => ((part + 0.055) / 1.055).powf(2.4),
    })
}

fn measure(jellyfish: Entity<Jellyfish>) -> impl IntoElement {
    let measured = move |bounds, _: &mut Window, cx: &mut gpui_kit::App| {
        jellyfish.update(cx, |jellyfish, _| jellyfish.bounds = bounds);
    };
    canvas(measured, |_, (), _, _| {}).absolute().size_full()
}

impl Render for Jellyfish {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("jellyfish")
            .relative()
            .size(px(SIDE))
            .on_mouse_move(cx.listener(|this, event, _, _| this.look(event)))
            .on_hover(cx.listener(|this, over: &bool, _, _| {
                if !over {
                    this.pointer = [0.; 2];
                }
            }))
            .child(measure(cx.entity()))
            .children(self.picture.clone().map(|picture| img(picture).size_full()))
    }
}

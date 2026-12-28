//! A picture to look at closely: fitted to its area, zoomed with the wheel or the toolbar about the pointer, dragged
//! to pan, double-clicked to zoom in or back to fit.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, Corners, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, PinchEvent, Pixels, Point, Render, RenderImage, ScrollDelta, ScrollEvent, SharedString,
    StatefulInteractiveElement as _, Styled as _, TouchPhase, Window, canvas, div, point, prelude::FluentBuilder as _,
    svg,
};

use crate::design::{color, control, corner_px, icon_px, px, reach, slim, text_px, touch};
use crate::i18n::t;

/// The furthest in a picture can be zoomed: each of its pixels 1024 points wide.
const DEEPEST: f32 = 1024.;
/// Each toolbar or key step zooms by this much.
const STEP: f32 = 1.25;
/// The room kept around a fitted picture.
const MARGIN: f32 = 32.;

/// Where the picture sits in its area and how large: its top left corner and points per pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

/// The view that shows all of a picture, centred, never larger than its own size.
pub fn fit(image: (f32, f32), area: (f32, f32)) -> View {
    let scale = ((area.0 - MARGIN).max(1.) / image.0)
        .min((area.1 - MARGIN).max(1.) / image.1)
        .min(1.);
    View {
        scale,
        x: (area.0 - image.0 * scale) / 2.,
        y: (area.1 - image.1 * scale) / 2.,
    }
}

/// `view` zoomed to `scale` about `anchor`, which stays over the same part of the picture.
pub fn zoom_at(view: View, scale: f32, anchor: (f32, f32)) -> View {
    let ratio = scale / view.scale;
    View {
        scale,
        x: anchor.0 - (anchor.0 - view.x) * ratio,
        y: anchor.1 - (anchor.1 - view.y) * ratio,
    }
}

/// `view` moved so enough of the picture stays in the area to grab it again.
pub fn contain(view: View, image: (f32, f32), area: (f32, f32)) -> View {
    let (width, height) = (image.0 * view.scale, image.1 * view.scale);
    let margin_x = 64f32.min(area.0 / 2.).min(width / 2.);
    let margin_y = 64f32.min(area.1 / 2.).min(height / 2.);
    View {
        x: view.x.max(margin_x - width).min(area.0 - margin_x),
        y: view.y.max(margin_y - height).min(area.1 - margin_y),
        ..view
    }
}

/// The viewer asks to be closed: its close button, Escape, or a click beside the picture.
pub struct Close;

pub struct ImageViewer {
    image: Arc<RenderImage>,
    name: SharedString,
    /// Shown at the toolbar's end, such as the picture's type.
    detail: Option<SharedString>,
    closable: bool,
    view: Rc<Cell<Option<View>>>,
    area: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where a pan started and the view then, while the button is held.
    grabbed: Option<(Point<Pixels>, View)>,
    /// Where the fingers on it were last, or the middle of them.
    fingers: Option<Point<Pixels>>,
    focus: FocusHandle,
}

impl EventEmitter<Close> for ImageViewer {}

impl Drop for ImageViewer {
    fn drop(&mut self) {
        crate::host::looks_at(None);
    }
}

impl Focusable for ImageViewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ImageViewer {
    pub fn new(image: Arc<RenderImage>, name: SharedString, closable: bool, cx: &mut Context<Self>) -> Self {
        Self {
            image,
            name,
            detail: None,
            closable,
            view: Rc::default(),
            area: Rc::default(),
            grabbed: None,
            fingers: None,
            focus: cx.focus_handle(),
        }
    }

    pub fn with_detail(mut self, detail: Option<String>) -> Self {
        self.detail = detail.map(SharedString::from);
        self
    }

    pub fn image(&self) -> &Arc<RenderImage> {
        &self.image
    }

    fn natural(&self) -> (f32, f32) {
        let size = self.image.size(0);
        (size.width.0.max(1) as f32, size.height.0.max(1) as f32)
    }

    fn area_size(&self) -> Option<(f32, f32)> {
        self.area
            .get()
            .map(|area| (f32::from(area.size.width), f32::from(area.size.height)))
    }

    fn fitted(&self) -> Option<View> {
        Some(fit(self.natural(), self.area_size()?))
    }

    /// How it is drawn: as it was moved and zoomed, or fitted.
    fn shown(&self) -> Option<View> {
        self.view.get().or_else(|| self.fitted())
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.view.set(None);
        cx.notify();
    }

    /// Zooms to `scale` about `anchor` in the area, its centre when none.
    fn zoom(&mut self, scale: f32, anchor: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let (Some(area), Some(fitted)) = (self.area_size(), self.fitted()) else {
            return;
        };
        let view = self.view.get().unwrap_or(fitted);
        let lowest = 0.01f32.min(fitted.scale / 10.);
        let scale = scale.clamp(lowest, DEEPEST);
        let anchor = anchor.unwrap_or((area.0 / 2., area.1 / 2.));
        self.view
            .set(Some(contain(zoom_at(view, scale, anchor), self.natural(), area)));
        cx.notify();
    }

    fn scale(&self) -> Option<f32> {
        self.shown().map(|view| view.scale)
    }

    fn step(&mut self, by: f32, cx: &mut Context<Self>) {
        if let Some(scale) = self.scale() {
            self.zoom(scale * by, None, cx);
        }
    }

    fn pan(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        let (Some(area), Some(view)) = (self.area_size(), self.shown()) else {
            return;
        };
        let moved = View {
            x: view.x + dx,
            y: view.y + dy,
            ..view
        };
        self.view.set(Some(contain(moved, self.natural(), area)));
        cx.notify();
    }

    /// A window point as one in the area.
    fn local(&self, at: Point<Pixels>) -> Option<(f32, f32)> {
        let area = self.area.get()?;
        Some((f32::from(at.x - area.origin.x), f32::from(at.y - area.origin.y)))
    }

    /// Whether `at` falls on the picture as drawn.
    fn on_picture(&self, at: Point<Pixels>) -> bool {
        let (Some((x, y)), Some(view)) = (self.local(at), self.shown()) else {
            return false;
        };
        let (width, height) = self.natural();
        x >= view.x && y >= view.y && x <= view.x + width * view.scale && y <= view.y + height * view.scale
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let pan = 48.;
        match event.keystroke.key.as_str() {
            "+" | "=" => self.step(STEP, cx),
            "-" => self.step(1. / STEP, cx),
            "0" => self.reset(cx),
            "1" => self.zoom(1., None, cx),
            "left" => self.pan(pan, 0., cx),
            "right" => self.pan(-pan, 0., cx),
            "up" => self.pan(0., pan, cx),
            "down" => self.pan(0., -pan, cx),
            "escape" if self.closable => cx.emit(Close),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if event.click_count == 2 {
            let (Some(fitted), Some(scale)) = (self.fitted(), self.scale()) else {
                return;
            };
            match scale > fitted.scale * 1.01 {
                true => self.reset(cx),
                false => self.zoom((scale * 2.).max(1.), self.local(event.position), cx),
            }
            return;
        }
        if self.closable && !self.on_picture(event.position) {
            return cx.emit(Close);
        }
        self.grabbed = self.shown().map(|view| (event.position, view));
    }

    fn moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((from, view)) = self.grabbed else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.grabbed = None;
            return;
        }
        let Some(area) = self.area_size() else {
            return;
        };
        let moved = View {
            x: view.x + f32::from(event.position.x - from.x),
            y: view.y + f32::from(event.position.y - from.y),
            ..view
        };
        self.view.set(Some(contain(moved, self.natural(), area)));
        cx.notify();
    }

    /// Fingers on it: it goes where they go, and is as much larger as they are further apart.
    fn pinched(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let before = self.fingers.replace(event.position);
        let Some(before) = before.filter(|_| event.phase == TouchPhase::Moved) else {
            return;
        };
        let by = event.position - before;
        self.pan(f32::from(by.x), f32::from(by.y), cx);
        if event.delta != 0.
            && let Some(scale) = self.scale()
        {
            self.zoom(scale * (1. + event.delta), self.local(event.position), cx);
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = match event.delta {
            ScrollDelta::Pixels(delta) => f32::from(delta.y),
            ScrollDelta::Lines(lines) | ScrollDelta::Pages(lines) => lines.y * 16.,
        };
        let factor = (delta.clamp(-500., 500.) * 0.002).exp();
        if let Some(scale) = self.scale() {
            self.zoom(scale * factor, self.local(event.position), cx);
        }
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let percent = self.scale().map_or_else(
            || "...".to_string(),
            |scale| format!("{}%", (scale * 1000.).round() / 10.),
        );
        let (width, height) = self.natural();
        let button = |id: &'static str, hint: &'static str| {
            let button = div()
                .id(id)
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .h(reach(28., 40.))
                .min_w(reach(28., 40.))
                .px(px(6.))
                .rounded(corner_px(6.))
                .cursor_pointer()
                .hover(|button| button.bg(color::hover()));
            control::hinted(button, t(hint))
        };
        let icon = |path: &'static str| svg().path(path).size(icon_px(14.)).text_color(color::ink_muted());
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.))
            .h(px(44.))
            .px(px(12.))
            .border_b_1()
            .border_color(color::edge_soft())
            .bg(color::surface())
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .child(control::hinted(
                div()
                    .id("viewer-name")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(color::ink())
                    .child(self.name.clone()),
                self.name.to_string(),
            ))
            .child(
                button("viewer-out", "drift.preview.zoomOut")
                    .child(icon("icons/minus.svg"))
                    .on_click(cx.listener(|viewer, _, _, cx| viewer.step(1. / STEP, cx))),
            )
            .child(
                div()
                    .min_w(px(if slim() { 44. } else { 64. }))
                    .text_center()
                    .child(percent),
            )
            .child(
                button("viewer-in", "drift.preview.zoomIn")
                    .child(icon("icons/plus.svg"))
                    .on_click(cx.listener(|viewer, _, _, cx| viewer.step(STEP, cx))),
            )
            .child(
                button("viewer-fit", "drift.lightbox.resetZoom")
                    .child(t("drift.lightbox.resetZoom"))
                    .on_click(cx.listener(|viewer, _, _, cx| viewer.reset(cx))),
            )
            .children((!slim()).then(|| {
                button("viewer-actual", "drift.lightbox.actualSize")
                    .child("1:1")
                    .on_click(cx.listener(|viewer, _, _, cx| viewer.zoom(1., None, cx)))
            }))
            .children((!slim()).then(|| {
                div()
                    .px(px(8.))
                    .text_color(color::ink_faint())
                    .child(format!("{width:.0} \u{d7} {height:.0}"))
            }))
            .children(
                self.detail
                    .clone()
                    .filter(|_| !slim())
                    .map(|detail| div().max_w(px(128.)).truncate().child(detail)),
            )
            .when(self.closable, |bar| {
                bar.child(
                    button("viewer-close", "common.close")
                        .child(icon("icons/x.svg"))
                        .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(Close))),
                )
            })
            .into_any_element()
    }
}

impl Render for ImageViewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (image, view, area, natural) = (self.image.clone(), self.view.clone(), self.area.clone(), self.natural());
        let picture = canvas(
            move |bounds, _, _| {
                crate::host::looks_at(Some(bounds));
                area.set(Some(bounds));
            },
            move |bounds, _, window, _| {
                let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let shown = view.get().unwrap_or_else(|| fit(natural, size));
                let at = Bounds {
                    origin: bounds.origin + point(gpui_kit::px(shown.x), gpui_kit::px(shown.y)),
                    size: gpui_kit::size(
                        gpui_kit::px(natural.0 * shown.scale),
                        gpui_kit::px(natural.1 * shown.scale),
                    ),
                };
                window.paint_image(bounds, at, Corners::default(), image, 0, false).ok();
            },
        )
        .size_full();
        let stage = div()
            .id("viewer-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .cursor_grab()
            .child(picture)
            .child(crate::wheel::Taken)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|viewer, event, window, cx| viewer.pressed(event, window, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|viewer, _: &MouseUpEvent, _, _| viewer.grabbed = None),
            )
            .on_mouse_move(cx.listener(|viewer, event, _, cx| viewer.moved(event, cx)))
            .on_pinch(cx.listener(|viewer, event, _, cx| viewer.pinched(event, cx)))
            .on_scroll(cx.listener(|viewer, event, _, cx| {
                viewer.wheel(event, cx);
                cx.stop_propagation();
            }));
        div()
            .id("image-viewer")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|viewer, event, _, cx| viewer.key(event, cx)))
            .flex()
            .flex_col()
            .size_full()
            .child(self.toolbar(cx))
            .child(stage)
            // It speaks of the wheel and keys.
            .children((!touch()).then(|| {
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(color::edge_soft())
                    .bg(color::surface())
                    .px(px(12.))
                    .py(px(6.))
                    .text_center()
                    .text_size(text_px(11.))
                    .text_color(color::ink_muted())
                    .child(t("drift.lightbox.controls"))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{View, contain, fit, zoom_at};

    #[test]
    fn a_small_picture_fits_at_its_own_size_centred() {
        assert_eq!(
            fit((100., 50.), (500., 300.)),
            View {
                scale: 1.,
                x: 200.,
                y: 125.
            }
        );
    }

    #[test]
    fn zooming_keeps_the_anchor_over_the_same_pixel() {
        let view = View {
            x: 10.,
            y: 20.,
            scale: 1.,
        };
        let zoomed = zoom_at(view, 2., (110., 70.));
        assert_eq!((zoomed.x, zoomed.y), (-90., -30.));
    }

    #[test]
    fn a_picture_dragged_away_stays_in_reach() {
        let far = View {
            x: 5000.,
            y: -5000.,
            scale: 1.,
        };
        let kept = contain(far, (200., 200.), (400., 400.));
        assert_eq!((kept.x, kept.y), (336., -136.));
    }
}

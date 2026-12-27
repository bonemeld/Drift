//! An HTML file as a page: the engine's pictures of it, one under another, scrolled as one.

use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use drift_types::api::PageStill;
use gpui_kit::{
    Context, Image, ImageFormat, InteractiveElement as _, IntoElement, ParentElement as _, Render, RenderImage,
    StatefulInteractiveElement as _, Styled as _, SvgRenderer, Window, div, img, prelude::FluentBuilder as _,
};

use crate::design::{color, px, text_px};
use crate::engine::Client;
use crate::i18n::t;

/// The room the preview's card has beside it, and the widest it gets.
const BESIDE: f32 = 50.;
const WIDEST: f32 = 1150.;

struct Slice {
    image: Arc<RenderImage>,
    height: f32,
}

enum Shown {
    Loading,
    Failed(String),
    Page { slices: Vec<Slice>, width: f32, cut: bool },
}

pub struct PageView {
    shown: Shown,
}

fn decode(still: PageStill, scale: f32, renderer: &SvgRenderer) -> Option<Shown> {
    let slices = still.slices.iter().map(|slice| {
        let png = BASE64.decode(slice).ok()?;
        let image = Image::from_bytes(ImageFormat::Png, png)
            .to_image_data(renderer.clone())
            .ok()?;
        let height = image.size(0).height.0 as f32 / scale;
        Some(Slice { image, height })
    });
    Some(Shown::Page {
        slices: slices.collect::<Option<_>>()?,
        width: still.width as f32,
        cut: still.cut,
    })
}

impl PageView {
    pub fn new(client: Client, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let width = (f32::from(window.viewport_size().width) - BESIDE).min(WIDEST).floor();
        let scale = window.scale_factor().clamp(1., 3.);
        let renderer = cx.svg_renderer();
        cx.spawn(async move |this, cx| {
            let shown = match client.draw_page(&path.to_string_lossy(), width, scale).await {
                Ok(still) => cx
                    .background_executor()
                    .spawn(async move { decode(still, scale, &renderer) })
                    .await
                    .unwrap_or_else(|| Shown::Failed(t("drift.preview.error").into())),
                Err(error) => Shown::Failed(error.to_string()),
            };
            this.update(cx, |this, cx| {
                this.shown = shown;
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self { shown: Shown::Loading }
    }

    /// Drops the pictures, as their pixels are not the window's to keep.
    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        if let Shown::Page { slices, .. } = std::mem::replace(&mut self.shown, Shown::Loading) {
            cx.defer(move |cx| {
                for slice in slices {
                    cx.drop_image(slice.image, None);
                }
            });
        }
    }
}

impl Render for PageView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let note = |text: String| {
            div()
                .m_auto()
                .p(px(24.))
                .text_size(text_px(14.))
                .text_color(color::ink_muted())
                .child(text)
                .into_any_element()
        };
        let body = match &self.shown {
            Shown::Loading => note(t("drift.preview.loading").into()),
            Shown::Failed(error) => note(error.clone()),
            Shown::Page { slices, width, cut } => div()
                .id("preview-page")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .bg(gpui_kit::white())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .mx_auto()
                        .w(gpui_kit::px(*width))
                        .children(slices.iter().map(|slice| {
                            img(slice.image.clone())
                                .flex_shrink_0()
                                .w(gpui_kit::px(*width))
                                .h(gpui_kit::px(slice.height))
                        })),
                )
                .when(*cut, |page| {
                    page.child(
                        div()
                            .p(px(16.))
                            .text_center()
                            .text_size(text_px(12.))
                            .bg(color::bg())
                            .text_color(color::ink_muted())
                            .child(t("drift.preview.pageCut")),
                    )
                })
                .into_any_element(),
        };
        let still = div()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(6.))
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(t("drift.preview.htmlStatic"));
        div().flex().flex_col().size_full().child(still).child(body)
    }
}

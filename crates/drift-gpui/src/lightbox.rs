//! A picture opened over the whole window: one the transcript shows, a file sent with a prompt, or one staged to send.

use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, Image, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderImage, Styled as _, Subscription, Window, div,
};

use crate::app::Shell;
use crate::design::color;
use crate::i18n::t;
use crate::viewer::{Close, ImageViewer};

/// The picture as its row holds it: decoded already, or the file's bytes.
#[derive(Clone)]
pub enum Source {
    Decoded(Arc<RenderImage>),
    Encoded(Arc<Image>),
}

#[derive(Clone)]
pub struct Shown {
    pub source: Source,
    pub name: Option<String>,
    pub mime: Option<String>,
}

pub struct Lightbox {
    viewer: Entity<ImageViewer>,
    /// Decoded for the lightbox alone, so let go of when it closes.
    owned: bool,
    _closing: Subscription,
}

fn viewer(image: Arc<RenderImage>, name: Option<String>, mime: Option<String>, cx: &mut App) -> Entity<ImageViewer> {
    let name = name.unwrap_or_else(|| t("drift.lightbox.image").to_string());
    cx.new(|cx| ImageViewer::new(image, name.into(), true, cx).with_detail(mime))
}

impl Shell {
    pub fn open_lightbox(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        let image = match shown.source {
            Source::Decoded(image) => {
                let viewer = viewer(image, shown.name, shown.mime, cx);
                return self.keep_lightbox(viewer, false, window, cx);
            }
            Source::Encoded(image) => image,
        };
        let renderer = cx.svg_renderer();
        let decoding = cx
            .background_executor()
            .spawn(async move { image.to_image_data(renderer) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(decoded) = decoding.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let viewer = viewer(decoded, shown.name, shown.mime, cx);
                this.keep_lightbox(viewer, true, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn keep_lightbox(&mut self, viewer: Entity<ImageViewer>, owned: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_lightbox(cx);
        let closing = cx.subscribe(&viewer, |shell, _, _: &Close, cx| shell.close_lightbox(cx));
        window.focus(&viewer.focus_handle(cx), cx);
        self.lightbox = Some(Lightbox {
            viewer,
            owned,
            _closing: closing,
        });
        cx.notify();
    }

    pub fn close_lightbox(&mut self, cx: &mut Context<Self>) {
        let Some(lightbox) = self.lightbox.take() else {
            return;
        };
        if lightbox.owned {
            let image = lightbox.viewer.read(cx).image().clone();
            cx.defer(move |cx| cx.drop_image(image, None));
        }
        cx.notify();
    }

    pub fn render_lightbox(&self) -> Option<AnyElement> {
        let lightbox = self.lightbox.as_ref()?;
        Some(
            div()
                .id("lightbox")
                .occlude()
                .absolute()
                .inset_0()
                .bg(color::bg())
                .child(lightbox.viewer.clone())
                .into_any_element(),
        )
    }
}

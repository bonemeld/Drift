//! Logos registries name for plugins, skills and servers. The engine fetches them; each is kept decoded while Drift runs.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement as _, ObjectFit, ParentElement as _, RenderImage, Styled as _,
    StyledImage as _, div, img,
};

use crate::app::Shell;
use crate::design::{color, corner_px, px, text_px};
use crate::transcript::picture;

/// Each address asked for, with its picture once it came; none while it is read or when there is none.
#[derive(Default)]
pub struct Logos(HashMap<String, Option<Arc<RenderImage>>>);

impl Shell {
    /// Reads the logo at `url`, unless it was asked for already.
    fn read_logo(&mut self, url: String, cx: &mut Context<Self>) {
        if self.logos.0.contains_key(&url) {
            return;
        }
        self.logos.0.insert(url.clone(), None);
        let (client, renderer) = (self.client.clone(), cx.svg_renderer());
        cx.spawn(async move |this, cx| {
            let blob = client.picture(&url).await.ok();
            let decoded = cx
                .background_executor()
                .spawn(async move { picture::decode(blob?, renderer) })
                .await;
            this.update(cx, |this, cx| {
                this.logos.0.insert(url, decoded);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The logo at `url`, or `title`'s initial until there is one, `size` points square; drawing it asks for it.
    pub fn logo_tile(&self, url: Option<&str>, (title, size): (&str, f32), cx: &mut Context<Self>) -> AnyElement {
        if let Some(url) = url.filter(|url| !self.logos.0.contains_key(*url)) {
            let (shell, url) = (cx.weak_entity(), url.to_string());
            cx.defer(move |cx| {
                shell.update(cx, |shell, cx| shell.read_logo(url, cx)).ok();
            });
        }
        let tile = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(size))
            .overflow_hidden()
            .rounded(corner_px(8.))
            .bg(color::raised());
        match url.and_then(|url| self.logos.0.get(url)).cloned().flatten() {
            Some(image) => tile.child(img(image).size_full().object_fit(ObjectFit::Cover)),
            None => tile
                .text_size(text_px(size * 0.4))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color::ink_muted())
                .child(title.chars().take(1).collect::<String>().to_uppercase()),
        }
        .into_any_element()
    }
}

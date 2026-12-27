//! A file sent with a prompt: an image as a thumbnail, anything else as a chip with its kind and name.

use std::sync::Arc;

use base64::Engine as _;
use gpui_kit::{
    AnyElement, Image, ImageFormat, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, img,
};

use super::{Scene, Transcript, TranscriptEvent};
use crate::design::{Cut as _, color, control, corner_px, px, text_px, type_};
use crate::i18n::t;
use crate::lightbox::{Shown, Source};

/// A part's file, as its row holds it.
pub struct Sent<'a> {
    pub id: &'a str,
    pub mime: &'a str,
    pub name: &'a str,
    pub url: &'a str,
    /// Set for an `@` mention: the workspace path it named.
    pub path: Option<&'a str>,
}

impl Transcript {
    /// The image a data URL holds, decoded once per part.
    fn image(&self, id: &str, mime: &str, url: &str) -> Option<Arc<Image>> {
        let mut images = self.images.borrow_mut();
        let decoded = images.entry(id.to_string()).or_insert_with(|| {
            let format = ImageFormat::from_mime_type(mime)?;
            let (_, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
            let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
            Some(Arc::new(Image::from_bytes(format, bytes)))
        });
        decoded.clone()
    }
}

fn kind(mime: &str) -> &'static str {
    t(match mime {
        "application/pdf" => "drift.attachment.kind.pdf",
        "text/csv" | "text/tab-separated-values" => "drift.attachment.kind.csv",
        _ if mime.starts_with("image/") => "drift.attachment.kind.image",
        _ => "drift.attachment.kind.text",
    })
}

pub fn view(scene: &Scene, file: Sent) -> AnyElement {
    if let Some(image) = scene.transcript.image(file.id, file.mime, file.url) {
        let shown = Shown {
            source: Source::Encoded(image.clone()),
            name: Some(file.name.to_string()),
            mime: Some(file.mime.to_string()),
        };
        let entity = scene.entity.clone();
        return div()
            .id(SharedString::from(format!("sent-{}", file.id)))
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                let shown = shown.clone();
                entity.update(cx, |_, cx| cx.emit(TranscriptEvent::ViewImage(shown)));
            })
            .child(
                img(image)
                    .size(px(80.))
                    .object_fit(ObjectFit::Cover)
                    .rounded(corner_px(6.))
                    .border_1()
                    .border_color(color::edge()),
            )
            .into_any_element();
    }
    let label = div()
        .rounded(corner_px(4.))
        .bg(color::overlay())
        .px(px(4.))
        .py(px(1.))
        .font_family(type_::code_font())
        .text_size(text_px(10.))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_color(color::accent())
        .child(kind(file.mime).to_uppercase());
    let event = match (file.path, file.url.starts_with("data:")) {
        (Some(path), _) => Some(TranscriptEvent::OpenFile {
            path: path.to_string(),
            line: None,
        }),
        (None, true) => Some(TranscriptEvent::SaveFile {
            name: file.name.to_string(),
            url: file.url.to_string(),
        }),
        (None, false) => None,
    };
    let chip = div()
        .id(SharedString::from(format!("sent-{}", file.id)))
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::edge())
        .bg(color::raised())
        .pl(px(6.))
        .pr(px(8.))
        .py(px(4.))
        .text_size(text_px(12.))
        .text_color(color::ink_muted())
        .child(label)
        .child(div().truncate().cut(file.path.unwrap_or(file.name).to_string()));
    let Some(event) = event else {
        return chip.into_any_element();
    };
    let entity = scene.entity.clone();
    let chip = chip
        .cursor_pointer()
        .hover(|chip| chip.border_color(color::edge_strong()).text_color(color::ink()))
        .on_click(move |_, _, cx| {
            let event = event.clone();
            entity.update(cx, |_, cx| cx.emit(event));
        });
    match file.path {
        Some(_) => chip.into_any_element(),
        None => control::hinted(chip, t("drift.attachment.download")).into_any_element(),
    }
}

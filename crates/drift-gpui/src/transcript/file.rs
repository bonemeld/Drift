//! A file sent with a prompt: an image as a thumbnail, anything else as a chip with its kind and name. Audio plays in
//! place; video opens in the system's own player.

use std::sync::Arc;

use base64::Engine as _;
use drift_types::media::Media;
use gpui_kit::{
    AnyElement, Context, Div, Image, ImageFormat, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, img, svg,
};

use super::{Scene, Transcript, TranscriptEvent};
use crate::design::{Cut as _, color, control, corner_px, icon_px, px, text_px, type_};
use crate::dock::process_span;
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
    /// Set for audio and video.
    pub media: Option<&'a Media>,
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
        _ if mime.starts_with("audio/") => "drift.attachment.kind.audio",
        _ if mime.starts_with("video/") => "drift.attachment.kind.video",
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
    if let Some(media) = file.media {
        return played(scene, &file, media);
    }
    let label = label(file.mime);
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
    let chip = chip(file.id)
        .child(label)
        .child(div().truncate().cut(file.path.unwrap_or(file.name).to_string()));
    let Some(event) = event else {
        return chip.into_any_element();
    };
    let entity = scene.entity.clone();
    let chip = pressed(chip).on_click(move |_, _, cx| {
        let event = event.clone();
        entity.update(cx, |_, cx| cx.emit(event));
    });
    match file.path {
        Some(_) => chip.into_any_element(),
        None => control::hinted(chip, t("drift.attachment.download")).into_any_element(),
    }
}

/// Audio or video: how long it is, and a press plays it.
fn played(scene: &Scene, file: &Sent, media: &Media) -> AnyElement {
    let playing = scene.transcript.plays(file.id);
    let (icon, hint) = match playing {
        true => ("icons/square.svg", "drift.attachment.stop"),
        false => ("icons/play.svg", "drift.attachment.play"),
    };
    let length = media
        .millis
        .map(|millis| process_span(i64::try_from(millis).unwrap_or(i64::MAX)));
    let chip = pressed(chip(file.id))
        .child(
            svg()
                .path(icon)
                .size(icon_px(14.))
                .flex_shrink_0()
                .text_color(color::accent()),
        )
        .child(label(file.mime))
        .child(div().truncate().cut(file.name.to_string()))
        .children(length.map(|length| div().flex_shrink_0().text_color(color::ink_faint()).child(length)));
    let press = Pressed {
        id: file.id.to_string(),
        name: file.name.to_string(),
        mime: file.mime.to_string(),
        url: file.url.to_string(),
        hash: media.hash.clone(),
    };
    let entity = scene.entity.clone();
    let chip = chip.on_click(move |_, _, cx| {
        let press = press.clone();
        entity.update(cx, |transcript, cx| transcript.press_media(press, cx));
    });

    control::hinted(chip, t(hint)).into_any_element()
}

/// Audio or video that was pressed.
#[derive(Clone)]
pub struct Pressed {
    id: String,
    pub name: String,
    mime: String,
    /// Where it is on the engine's computer.
    pub url: String,
    pub hash: Option<String>,
}

impl Transcript {
    fn plays(&self, id: &str) -> bool {
        self.playing.as_ref().is_some_and(|(playing, _)| playing == id)
    }

    /// Plays audio here, or stops it; video, and audio too large to be kept, opens in the system's player.
    fn press_media(&mut self, pressed: Pressed, cx: &mut Context<Self>) {
        if self.playing.take_if(|(playing, _)| *playing == pressed.id).is_some() {
            return cx.notify();
        }
        let Some(hash) = pressed.hash.clone().filter(|_| pressed.mime.starts_with("audio/")) else {
            return cx.emit(TranscriptEvent::OpenMedia(pressed));
        };
        let client = self.client.clone();
        let (id, mime) = (pressed.id.clone(), pressed.mime.clone());
        let playing = cx.spawn(async move |this, cx| {
            let played = match client.blob(&hash).await.ok().and_then(|blob| decoded(&blob.data)) {
                Some(bytes) => {
                    let sound = async move { crate::host::sound::play(bytes, &mime).await };
                    cx.background_executor().spawn(sound).await
                }
                None => Err(String::new()),
            };
            this.update(cx, |this, cx| {
                this.playing = None;
                // The system may still play what this one cannot.
                if played.is_err() {
                    cx.emit(TranscriptEvent::OpenMedia(pressed));
                }
                cx.notify();
            })
            .ok();
        });
        self.playing = Some((id, playing));
        cx.notify();
    }
}

pub fn decoded(data: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(data).ok()
}

fn label(mime: &str) -> Div {
    div()
        .flex_shrink_0()
        .rounded(corner_px(4.))
        .bg(color::overlay())
        .px(px(4.))
        .py(px(1.))
        .font_family(type_::code_font())
        .text_size(text_px(10.))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_color(color::accent())
        .child(kind(mime).to_uppercase())
}

fn chip(id: &str) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("sent-{id}")))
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
}

fn pressed(chip: Stateful<Div>) -> Stateful<Div> {
    chip.cursor_pointer()
        .hover(|chip| chip.border_color(color::edge_strong()).text_color(color::ink()))
}

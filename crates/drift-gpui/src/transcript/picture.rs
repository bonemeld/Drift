//! Pictures tool calls returned, by content hash: read from the engine once, decoded off the window's thread, and kept
//! within a budget, the one drawn longest ago going first. A finished call shows them as its row's thumbnails, a read
//! as its body, a generated image under its row.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use drift_types::api::BlobImage;
use drift_types::session::ToolStatus;
use gpui_kit::{
    AnyElement, Div, Image, ImageFormat, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    RenderImage, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, SvgRenderer, div, img,
};

use super::{Scene, TranscriptEvent};
use crate::design::{color, corner_px, px, text_px, type_};
use crate::lightbox::{Shown, Source};
use crate::tools::Call;

/// Decoded pixels kept before the picture drawn longest ago goes; those on screen always stay.
const BUDGET: usize = 64 * 1024 * 1024;
/// A row's end shows this many thumbnails and counts the rest.
const THUMBNAILS: usize = 3;
/// The most room a picture takes in the transcript's column.
const WIDEST: f32 = 720.;
const TALLEST: f32 = 256.;

#[derive(Default)]
pub struct Pictures {
    known: HashMap<String, Picture>,
    /// Hashes a row drew that nobody has asked the engine for yet.
    wanted: Vec<String>,
    /// Decoded bytes held.
    held: usize,
    /// Counts the transcript's frames, so a picture drawn in the latest is never the one to go.
    frame: u64,
}

enum Picture {
    Reading,
    Ready {
        image: Arc<RenderImage>,
        bytes: usize,
        drawn: u64,
    },
    /// The engine has no such picture, or it would not decode.
    Missing,
}

impl Pictures {
    /// The picture `hash` names, once read; the first ask queues it to be read.
    pub fn get(&mut self, hash: &str) -> Option<Arc<RenderImage>> {
        match self.known.get_mut(hash) {
            Some(Picture::Ready { image, drawn, .. }) => {
                *drawn = self.frame;
                Some(image.clone())
            }
            Some(_) => None,
            None => {
                if !self.wanted.iter().any(|wanted| wanted == hash) {
                    self.wanted.push(hash.to_string());
                }
                None
            }
        }
    }

    pub fn missing(&self, hash: &str) -> bool {
        matches!(self.known.get(hash), Some(Picture::Missing))
    }

    /// The pictures on screen alone are more than the budget.
    pub fn full(&self) -> bool {
        self.held > BUDGET
    }

    pub fn next_frame(&mut self) {
        self.frame += 1;
    }

    pub fn wants(&self) -> bool {
        !self.wanted.is_empty()
    }

    /// The hashes to read now, each marked as being read.
    pub fn take_wanted(&mut self) -> Vec<String> {
        let wanted = std::mem::take(&mut self.wanted);
        for hash in &wanted {
            self.known.insert(hash.clone(), Picture::Reading);
        }
        wanted
    }

    /// Keeps a picture just read, and hands back those that made room for it, for the window to let go of.
    pub fn put(&mut self, hash: String, image: Option<Arc<RenderImage>>) -> Vec<Arc<RenderImage>> {
        let picture = match image {
            Some(image) => {
                let size = image.size(0);
                let bytes = size.width.0.max(0) as usize * size.height.0.max(0) as usize * 4 * image.frame_count();
                self.held += bytes;
                Picture::Ready {
                    image,
                    bytes,
                    drawn: self.frame,
                }
            }
            None => Picture::Missing,
        };
        self.known.insert(hash, picture);
        let mut dropped = Vec::new();
        while self.held > BUDGET {
            let oldest = self
                .known
                .iter()
                .filter_map(|(hash, picture)| match picture {
                    Picture::Ready { drawn, .. } if *drawn < self.frame => Some((*drawn, hash.clone())),
                    _ => None,
                })
                .min();
            let Some((_, hash)) = oldest else {
                break;
            };
            if let Some(Picture::Ready { image, bytes, .. }) = self.known.remove(&hash) {
                self.held -= bytes;
                dropped.push(image);
            }
        }
        dropped
    }
}

/// A picture as the engine sent it, decoded for drawing.
pub fn decode(blob: BlobImage, renderer: SvgRenderer) -> Option<Arc<RenderImage>> {
    let format = ImageFormat::from_mime_type(&blob.mime)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(blob.data).ok()?;
    Image::from_bytes(format, bytes).to_image_data(renderer).ok()
}

/// The pictures a finished call put in the model's context; a PDF is kept the same way but is no picture.
pub fn hashes<'a>(call: &Call<'a>) -> Vec<&'a str> {
    if call.status != ToolStatus::Done {
        return Vec::new();
    }
    let images = call.meta.and_then(|meta| meta.images.as_deref()).unwrap_or_default();
    images
        .iter()
        .filter(|image| image.mime.starts_with("image/"))
        .filter_map(|image| image.hash.as_deref())
        .collect()
}

/// The pictures a call returned to the model, such as a browser's screenshot; a generated one shows under its row.
pub fn returned<'a>(call: &Call<'a>) -> Vec<&'a str> {
    match call.name {
        "generate_image" => Vec::new(),
        _ => hashes(call),
    }
}

/// The image a finished `generate_image` call saved.
pub fn generated<'a>(call: &Call<'a>) -> Option<&'a str> {
    if call.name != "generate_image" || call.status != ToolStatus::Done {
        return None;
    }
    let images = call.meta.and_then(|meta| meta.images.as_deref()).unwrap_or_default();
    images.iter().find_map(|image| image.hash.as_deref())
}

/// `element` showing `image`, which a click opens over the whole window.
fn opens(scene: &Scene, id: String, image: Arc<RenderImage>, element: Div) -> AnyElement {
    let entity = scene.entity.clone();
    element
        .id(SharedString::from(id))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let shown = Shown {
                source: Source::Decoded(image.clone()),
                name: None,
                mime: None,
            };
            entity.update(cx, |_, cx| cx.emit(TranscriptEvent::ViewImage(shown)));
        })
        .into_any_element()
}

/// A picture at its own size, made smaller to fit the column; nothing until it is read.
pub fn view(scene: &Scene, hash: &str) -> Option<AnyElement> {
    let image = scene.transcript.pictures.borrow_mut().get(hash)?;
    let size = image.size(0);
    let (width, height) = (size.width.0.max(1) as f32, size.height.0.max(1) as f32);
    let scale = (WIDEST / width).min(TALLEST / height).min(1.);
    let frame = div()
        .flex_shrink_0()
        .w(px(width * scale + 2.))
        .h(px(height * scale + 2.))
        .max_w_full()
        .overflow_hidden()
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::edge())
        .child(img(image.clone()).size_full().object_fit(ObjectFit::Contain));
    Some(opens(scene, format!("picture-{hash}"), image, frame))
}

/// Several pictures side by side, wrapping.
pub fn gallery(scene: &Scene, hashes: &[&str]) -> Option<AnyElement> {
    let shown: Vec<AnyElement> = hashes.iter().filter_map(|hash| view(scene, hash)).collect();
    (!shown.is_empty()).then(|| div().flex().flex_wrap().gap(px(8.)).children(shown).into_any_element())
}

/// Small squares at a row's end of the pictures its calls returned, and how many more there are.
pub fn thumbnails(scene: &Scene, hashes: &[&str]) -> Option<AnyElement> {
    let squares: Vec<AnyElement> = hashes
        .iter()
        .take(THUMBNAILS)
        .filter_map(|hash| {
            let image = scene.transcript.pictures.borrow_mut().get(hash)?;
            let square = div()
                .size(px(24.))
                .flex_shrink_0()
                .overflow_hidden()
                .rounded(corner_px(4.))
                .border_1()
                .border_color(color::edge())
                .child(img(image.clone()).size_full().object_fit(ObjectFit::Cover));
            Some(opens(scene, format!("thumbnail-{hash}"), image, square))
        })
        .collect();
    let more = hashes.len().saturating_sub(THUMBNAILS);
    (!squares.is_empty()).then(|| {
        div()
            .ml_auto()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.))
            .children(squares)
            .children((more > 0).then(|| {
                div()
                    .font_family(type_::code_font())
                    .text_size(text_px(12.))
                    .text_color(color::ink_faint())
                    .child(format!("+{more}"))
            }))
            .into_any_element()
    })
}

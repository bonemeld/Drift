//! The user's own picture behind the conversation, with the theme's background over it as much as they chose.

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, Context, IntoElement as _, ObjectFit, ParentElement as _, PathPromptOptions, RenderImage, Styled as _,
    StyledImage as _, div, img,
};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, Frame, ImageReader, imageops};
use serde::{Deserialize, Serialize};

use crate::app::Shell;
use crate::design::color;
use crate::i18n::t_with;

const FILE: &str = "backdrop.jpg";
/// The longest side a picture is kept at: sharp on a large screen, and light to draw.
const LONGEST: u32 = 2400;
const QUALITY: u8 = 86;
/// A blurred picture has nothing fine left in it, so it is blurred and drawn this much smaller.
const SHRINK: u32 = 4;
/// In points, how blurred it can be.
pub const BLUR: (f32, f32) = (0., 24.);
/// How much of it can show.
pub const STRENGTH: (f32, f32) = (0.05, 1.);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backdrop {
    /// There is a picture.
    pub on: bool,
    /// How much of the theme's background covers it.
    pub dim: f32,
    pub blur: f32,
}

impl Default for Backdrop {
    fn default() -> Self {
        Self {
            on: false,
            dim: 0.7,
            blur: 0.,
        }
    }
}

fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
    ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?
        .decode()
        .map_err(|error| error.to_string())
}

/// Keeps `picture` in `folder` as a JPEG no larger than it needs to be.
pub fn keep(picture: &[u8], folder: &Path) -> Result<(), String> {
    let mut picture = decode(picture)?;
    if picture.width().max(picture.height()) > LONGEST {
        picture = picture.resize(LONGEST, LONGEST, imageops::FilterType::Triangle);
    }
    let mut bytes = Vec::new();
    picture
        .to_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, QUALITY))
        .map_err(|error| error.to_string())?;
    std::fs::write(folder.join(FILE), bytes).map_err(|error| error.to_string())
}

/// The picture in `folder`, blurred, as the window draws it.
fn drawn(folder: &Path, blur: f32) -> Result<Arc<RenderImage>, String> {
    let bytes = std::fs::read(folder.join(FILE)).map_err(|error| error.to_string())?;
    let mut picture = decode(&bytes)?;
    if blur > 0. {
        let small = picture.thumbnail(picture.width() / SHRINK, picture.height() / SHRINK);
        picture = small.fast_blur(blur / SHRINK as f32);
    }
    let mut pixels = picture.into_rgba8();
    // The window's surface is blue first.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

impl Shell {
    /// Reads the picture again as the preferences have it, or lets go of it.
    pub fn read_backdrop(&mut self, cx: &mut Context<Self>) {
        let wanted = self.prefs.backdrop;
        if !wanted.on {
            self.show_backdrop(None, cx);
            return;
        }
        let folder = self.prefs.folder();
        let drawing = cx
            .background_executor()
            .spawn(async move { drawn(&folder, wanted.blur) });
        cx.spawn(async move |this, cx| {
            let drawn = drawing.await;
            this.update(cx, |shell, cx| {
                // A newer choice draws its own.
                if shell.prefs.backdrop.on == wanted.on && shell.prefs.backdrop.blur == wanted.blur {
                    match drawn {
                        Ok(picture) => shell.show_backdrop(Some(picture), cx),
                        Err(error) => eprintln!("drift: the background picture was not read: {error}"),
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn show_backdrop(&mut self, picture: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(old) = std::mem::replace(&mut self.backdrop, picture) {
            cx.defer(move |cx| cx.drop_image(old, None));
        }
        cx.notify();
    }

    pub fn change_backdrop(&mut self, change: impl FnOnce(&mut Backdrop), cx: &mut Context<Self>) {
        let before = self.prefs.backdrop;
        self.prefs.update(|prefs| change(&mut prefs.backdrop));
        let now = self.prefs.backdrop;
        if (before.on, before.blur) != (now.on, now.blur) {
            self.read_backdrop(cx);
        }
        cx.notify();
    }

    /// Asks for a picture and puts it behind the conversation.
    pub fn choose_backdrop(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let folder = self.prefs.folder();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let kept = cx
                .background_executor()
                .spawn(async move {
                    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
                    keep(&bytes, &folder)
                })
                .await;
            this.update(cx, |shell, cx| {
                let error = kept.err();
                if error.is_none() {
                    shell.prefs.update(|prefs| prefs.backdrop.on = true);
                    shell.read_backdrop(cx);
                }
                if let Some(settings) = shell.settings() {
                    settings.error = error.map(|reason| t_with("drift.backdrop.failed", &[("reason", &reason)]));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The picture under everything in the conversation's column.
    pub fn render_backdrop(&self) -> Option<AnyElement> {
        let picture = self.backdrop.clone()?;
        let layer = || div().absolute().inset_0().size_full();
        Some(
            layer()
                .overflow_hidden()
                .child(img(picture).size_full().object_fit(ObjectFit::Cover))
                .child(layer().bg(color::bg().opacity(self.prefs.backdrop.dim)))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_picture_is_kept_smaller_and_drawn_blue_first() {
        let folder = std::env::temp_dir().join(format!("drift-backdrop-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let red = image::RgbImage::from_pixel(4800, 1200, image::Rgb([250, 10, 20]));
        let mut png = Vec::new();
        red.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();

        keep(&png, &folder).unwrap();
        let sharp = drawn(&folder, 0.).unwrap();
        let size = sharp.size(0);
        assert_eq!((size.width.0, size.height.0), (2400, 600));
        let first = &sharp.as_bytes(0).unwrap()[..4];
        assert!(first[0] < 40 && first[2] > 230, "{first:?}");
        assert_eq!(drawn(&folder, 8.).unwrap().size(0).width.0, 600);
        assert!(keep(b"not a picture", &folder).is_err());
        std::fs::remove_dir_all(&folder).ok();
    }
}

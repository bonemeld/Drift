//! Files put with a prompt: chosen with the paperclip, dropped on the window, or pasted as an image. Text goes
//! as text, images and PDFs as they are; the engine decides what the model can read.

use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use drift_types::session::Part;
use gpui_kit::{
    AnyElement, Context, Div, Image, ImageFormat, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task, Window, div, img,
    prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px, touch};
use crate::host::files::{self, File};
use crate::i18n::{t, t_with};

const MIB: usize = 1024 * 1024;
/// How much of a file is looked at to tell text from a binary.
const SNIFF: usize = 8192;
const ARCHIVES: [&str; 14] = [
    "7z", "apk", "bz2", "cab", "dmg", "gz", "iso", "jar", "rar", "tar", "tgz", "xz", "zip", "zst",
];
const BINARIES: [&str; 9] = ["bin", "dll", "dylib", "exe", "msi", "o", "obj", "so", "wasm"];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Table,
    Image,
    Pdf,
}

impl Kind {
    fn limit(self) -> usize {
        match self {
            Self::Text => 2 * MIB,
            Self::Table => 5 * MIB,
            Self::Image => 10 * MIB,
            Self::Pdf => 20 * MIB,
        }
    }

    fn name(self) -> &'static str {
        t(match self {
            Self::Text => "drift.attachment.kind.text",
            Self::Table => "drift.attachment.kind.csv",
            Self::Image => "drift.attachment.kind.image",
            Self::Pdf => "drift.attachment.kind.pdf",
        })
    }
}

/// A file waiting to go with the next prompt.
pub struct Staged {
    id: u64,
    name: String,
    mime: String,
    size: usize,
    url: String,
    thumbnail: Option<Arc<Image>>,
}

/// What a file is, from its first bytes and then its name: `Err` says why it cannot go.
fn kind(name: &str, bytes: &[u8]) -> Result<(Kind, &'static str, Option<ImageFormat>), String> {
    let extension = name
        .rsplit_once('.')
        .map_or("", |(_, extension)| extension)
        .to_lowercase();
    let starts = |magic: &[u8]| bytes.starts_with(magic);
    let unsupported = || Err(t_with("drift.composer.fileUnsupported", &[("filename", name)]));
    if starts(b"PK\x03\x04")
        || starts(b"MZ")
        || ARCHIVES.contains(&extension.as_str())
        || BINARIES.contains(&extension.as_str())
    {
        return unsupported();
    }
    let image = |mime, format| Ok((Kind::Image, mime, Some(format)));
    match () {
        _ if starts(b"%PDF") => return Ok((Kind::Pdf, "application/pdf", None)),
        _ if starts(b"\x89PNG") => return image("image/png", ImageFormat::Png),
        _ if starts(b"\xff\xd8\xff") => return image("image/jpeg", ImageFormat::Jpeg),
        _ if starts(b"GIF8") => return image("image/gif", ImageFormat::Gif),
        _ if starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => return image("image/webp", ImageFormat::Webp),
        _ => {}
    }
    let head = &bytes[..bytes.len().min(SNIFF)];
    if head.contains(&0) {
        return unsupported();
    }
    if std::str::from_utf8(bytes).is_err() {
        return Err(t_with("drift.composer.fileInvalidUtf8", &[("filename", name)]));
    }
    Ok(match extension.as_str() {
        "csv" => (Kind::Table, "text/csv", None),
        "tsv" => (Kind::Table, "text/tab-separated-values", None),
        _ => (Kind::Text, "text/plain", None),
    })
}

/// A file made ready to send, or why it cannot be.
fn prepare(id: u64, name: String, bytes: Vec<u8>) -> Result<Staged, String> {
    let (kind, mime, format) = kind(&name, &bytes)?;
    if bytes.len() > kind.limit() {
        let limit = format!("{} MB", kind.limit() / MIB);
        let said = t_with(
            "drift.composer.fileTooLarge",
            &[("filename", &name), ("limit", &limit), ("kind", kind.name())],
        );
        return Err(said);
    }
    let url = format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    );
    Ok(Staged {
        id,
        size: bytes.len(),
        mime: mime.into(),
        thumbnail: format.map(|format| Arc::new(Image::from_bytes(format, bytes))),
        name,
        url,
    })
}

impl Shell {
    /// The paperclip: asks for files and stages them.
    pub fn pick_files(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.writable(cx) {
            self.attach(files::pick(true, cx), cx);
        }
    }

    /// Stages files dropped on the window.
    pub fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.writable(cx) {
            self.attach(files::read(paths, cx), cx);
        }
    }

    /// Stages each file that can go with the prompt; one that cannot is said.
    pub fn attach(&mut self, read: Task<Vec<File>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let files = read.await;
            let Ok(first) = this.update(cx, |this, _| {
                let first = this.next_attachment;
                this.next_attachment += files.len() as u64;
                first
            }) else {
                return;
            };
            let prepared = cx.background_executor().spawn(async move {
                files
                    .into_iter()
                    .zip(first..)
                    .map(|(file, id)| prepare(id, file.name, file.bytes?))
                    .collect::<Vec<_>>()
            });
            let staged = prepared.await;
            this.update(cx, |this, cx| this.stage(staged, cx)).ok();
        })
        .detach();
    }

    /// An image on the clipboard goes with the prompt; `false` leaves the paste to the text box.
    pub fn paste_image(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.writable(cx) {
            return false;
        }
        let Some(clipboard) = cx.read_from_clipboard() else {
            return false;
        };
        let pasted = clipboard.entries().iter().find_map(|entry| match entry {
            gpui_kit::ClipboardEntry::Image(image) => Some(image.clone()),
            _ => None,
        });
        let Some(image) = pasted else {
            return false;
        };
        let id = self.next_attachment;
        self.next_attachment += 1;
        let extension = match image.format {
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
            ImageFormat::Gif => "gif",
            _ => "png",
        };
        let staged = prepare(id, format!("pasted-{id}.{extension}"), image.bytes);
        self.stage(vec![staged], cx);
        true
    }

    fn stage(&mut self, staged: Vec<Result<Staged, String>>, cx: &mut Context<Self>) {
        let mut refused = Vec::new();
        for file in staged {
            match file {
                Ok(file) => self.attachments.push(file),
                Err(why) => refused.push(why),
            }
        }
        if !refused.is_empty() {
            self.fail_with(refused.join(" "), cx);
        }
        cx.notify();
    }

    fn unstage(&mut self, id: u64, cx: &mut Context<Self>) {
        self.attachments.retain(|file| file.id != id);
        cx.notify();
    }

    /// The staged files as parts of the prompt being sent, which takes them.
    pub fn attachment_parts(&mut self) -> Vec<Part> {
        self.attachments
            .drain(..)
            .map(|file| Part::File {
                mime: file.mime,
                name: file.name,
                url: file.url,
                path: None,
                image: None,
            })
            .collect()
    }
}

pub fn size_label(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < MIB {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{} MB", bytes.div_ceil(MIB))
    }
}

/// How large a staged picture is shown.
const PICTURE: f32 = 72.;

/// Takes the staged file `id` out.
fn unstage(id: u64, cx: &mut Context<Shell>) -> Stateful<Div> {
    let button = div()
        .id(SharedString::from(format!("unstage-{id}")))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(20.))
        .cursor_pointer()
        .on_click(cx.listener(move |shell, _, _, cx| {
            cx.stop_propagation();
            shell.unstage(id, cx);
        }))
        .child(
            svg()
                .path("icons/x.svg")
                .size(icon_px(12.))
                .text_color(color::ink_muted()),
        );
    control::hinted(button, t("prompt.attachment.remove"))
}

/// A staged picture: itself, its size along the bottom and a way to take it out on its corner.
fn picture(file: &Staged, image: &Arc<Image>, cx: &mut Context<Shell>) -> AnyElement {
    let group = SharedString::from(format!("staged-{}", file.id));
    let shown = crate::lightbox::Shown {
        source: crate::lightbox::Source::Encoded(image.clone()),
        name: Some(file.name.clone()),
        mime: Some(file.mime.clone()),
    };
    let size = div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .py(px(1.))
        .rounded_b(corner_px(7.))
        .bg(gpui_kit::black().opacity(0.55))
        .text_center()
        .text_size(text_px(11.))
        .text_color(gpui_kit::white().opacity(0.9))
        .child(size_label(file.size));
    let tile = div()
        .id(group.clone())
        .relative()
        .size(px(PICTURE))
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::edge())
        .hover(|tile| tile.border_color(color::edge_strong()))
        .cursor_pointer()
        .on_click(cx.listener(move |shell, _, window, cx| shell.open_lightbox(shown.clone(), window, cx)))
        .child(
            img(image.clone())
                .size_full()
                .rounded(corner_px(7.))
                .object_fit(ObjectFit::Cover),
        )
        .child(size);
    let remove = unstage(file.id, cx)
        .absolute()
        .top(px(-7.))
        .right(px(-7.))
        .rounded_full()
        .border_1()
        .border_color(color::edge_strong())
        .bg(color::overlay())
        .when(!touch(), |button| {
            button.invisible().group_hover(group.clone(), |button| button.visible())
        });
    div()
        .group(group)
        .relative()
        .child(control::hinted(tile, file.name.clone()))
        .child(remove)
        .into_any_element()
}

/// Any other staged file: its icon, name and size, and a way to take it out.
fn chip(file: &Staged, cx: &mut Context<Shell>) -> AnyElement {
    let about = div()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .truncate()
                .text_size(text_px(12.))
                .text_color(color::ink())
                .child(file.name.clone()),
        )
        .child(
            div()
                .text_size(text_px(11.))
                .text_color(color::ink_faint())
                .child(size_label(file.size)),
        );
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .max_w(px(240.))
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::edge())
        .bg(color::raised().opacity(0.5))
        .pl(px(8.))
        .pr(px(4.))
        .py(px(4.))
        .child(crate::filetype::icon(&file.name, 18.))
        .child(about)
        .child(
            unstage(file.id, cx)
                .rounded(corner_px(4.))
                .hover(|button| button.bg(color::hover())),
        )
        .into_any_element()
}

/// The staged files over the text box, pictures as themselves and the rest by name.
pub fn chips(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if shell.attachments.is_empty() && shell.comments.is_empty() {
        return None;
    }
    let comments = crate::comments::chips(shell, cx);
    let files = shell.attachments.iter().map(|file| match &file.thumbnail {
        Some(image) => picture(file, image, cx),
        None => chip(file, cx),
    });
    let files: Vec<_> = files.collect();
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(px(8.))
            .px(px(12.))
            .pt(px(12.))
            .children(comments)
            .children(files)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{Kind, kind};

    #[test]
    fn a_file_is_known_by_its_first_bytes_then_its_name() {
        assert!(matches!(kind("a.bin.txt", b"%PDF-1.7"), Ok((Kind::Pdf, _, _))));
        assert!(matches!(
            kind("shot", b"\x89PNG\r\n"),
            Ok((Kind::Image, "image/png", _))
        ));
        assert!(matches!(
            kind("rows.csv", b"a,b\n1,2"),
            Ok((Kind::Table, "text/csv", _))
        ));
        assert!(matches!(
            kind("notes", b"plain words"),
            Ok((Kind::Text, "text/plain", _))
        ));
        assert!(kind("app.zip", b"PK\x03\x04").is_err());
        assert!(kind("blob", b"ab\0cd").is_err());
        assert!(kind("latin1.txt", b"caf\xe9").is_err());
    }
}

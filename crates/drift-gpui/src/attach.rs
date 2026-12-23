//! Files put with a prompt: chosen with the paperclip, dropped on the window, or pasted as an image. Text goes
//! as text, images and PDFs as they are; the engine decides what the model can read.

use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use drift_engine::session::types::Part;
use gpui_kit::{
    AnyElement, Context, Image, ImageFormat, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, img, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px};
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

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl Shell {
    /// The paperclip: asks for files and stages them.
    pub fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                this.update(cx, |this, cx| this.attach_paths(paths, cx)).ok();
            }
        })
        .detach();
    }

    /// Reads files off the window's thread and stages each that can go; a folder or a file that cannot is said.
    pub fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let first = self.next_attachment;
        self.next_attachment += paths.len() as u64;
        let read = cx.background_executor().spawn(async move {
            paths
                .into_iter()
                .zip(first..)
                .map(|(path, id)| {
                    let name = file_name(&path);
                    if path.is_dir() {
                        return Err(t("drift.composer.folderUnsupported").to_string());
                    }
                    let bytes = std::fs::read(&path)
                        .map_err(|_| t_with("drift.composer.fileReadFailed", &[("filename", &name)]))?;
                    prepare(id, name, bytes)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let staged = read.await;
            this.update(cx, |this, cx| this.stage(staged, cx)).ok();
        })
        .detach();
    }

    /// An image on the clipboard goes with the prompt; `false` leaves the paste to the text box.
    pub fn paste_image(&mut self, cx: &mut Context<Self>) -> bool {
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

/// The staged files over the text box, each with its kind and size and a way to take it out.
pub fn chips(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if shell.attachments.is_empty() && shell.comments.is_empty() {
        return None;
    }
    let comments = crate::comments::chips(shell, cx);
    let chips = shell.attachments.iter().map(|file| {
        let id = file.id;
        let preview = match &file.thumbnail {
            Some(image) => {
                let shown = crate::lightbox::Shown {
                    source: crate::lightbox::Source::Encoded(image.clone()),
                    name: Some(file.name.clone()),
                    mime: Some(file.mime.clone()),
                };
                div()
                    .id(SharedString::from(format!("staged-{id}")))
                    .cursor_pointer()
                    .on_click(cx.listener(move |shell, _, window, cx| shell.open_lightbox(shown.clone(), window, cx)))
                    .child(img(image.clone()).size(px(28.)).rounded(corner_px(4.)))
                    .into_any_element()
            }
            None => svg()
                .path("icons/file-text.svg")
                .size(icon_px(16.))
                .text_color(color::ink_faint())
                .into_any_element(),
        };
        let remove = div()
            .id(SharedString::from(format!("unstage-{id}")))
            .rounded(corner_px(4.))
            .p(px(2.))
            .cursor_pointer()
            .hover(|button| button.bg(color::raised()))
            .on_click(cx.listener(move |shell, _, _, cx| shell.unstage(id, cx)))
            .child(
                svg()
                    .path("icons/x.svg")
                    .size(icon_px(12.))
                    .text_color(color::ink_faint()),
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
            .pl(px(6.))
            .pr(px(4.))
            .py(px(4.))
            .child(preview)
            .child(
                div()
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
                            .text_size(text_px(10.4))
                            .text_color(color::ink_faint())
                            .child(size_label(file.size)),
                    ),
            )
            .child(control::hinted(remove, t("prompt.attachment.remove")))
    });
    Some(
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .px(px(12.))
            .pt(px(10.))
            .children(comments)
            .children(chips)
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

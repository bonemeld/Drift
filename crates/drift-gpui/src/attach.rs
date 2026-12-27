//! Files put with a prompt: chosen with the paperclip, dropped on the window, or pasted as an image. Text goes
//! as text, images and PDFs as they are; the engine decides what the model can read. Audio and video go whole where the
//! model takes them, and otherwise as the file's path, which their chips say.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use drift_types::catalog::Model;
use drift_types::media::{self, Carried, Facts, Refusal};
use drift_types::session::Part;
use gpui_kit::{
    AnyElement, Context, Div, Image, ImageFormat, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task, Window, div, img,
    prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px, touch};
use crate::dock::process_span;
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
    Media(media::Kind),
}

impl Kind {
    fn limit(self) -> usize {
        match self {
            Self::Text => 2 * MIB,
            Self::Table => 5 * MIB,
            Self::Image => 10 * MIB,
            Self::Pdf => 20 * MIB,
            Self::Media(_) => media::MOST_KEPT as usize,
        }
    }

    fn name(self) -> &'static str {
        t(match self {
            Self::Text => "drift.attachment.kind.text",
            Self::Table => "drift.attachment.kind.csv",
            Self::Image => "drift.attachment.kind.image",
            Self::Pdf => "drift.attachment.kind.pdf",
            Self::Media(media::Kind::Audio) => "drift.attachment.kind.audio",
            Self::Media(media::Kind::Video) => "drift.attachment.kind.video",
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
    /// A PDF's first page.
    cover: Option<Arc<Image>>,
    /// How much is in it: a text's lines, a table's rows and columns, a PDF's pages; else its size.
    detail: String,
    /// How a text or table begins.
    beginning: String,
    /// How long audio or video plays, where it says.
    millis: Option<u64>,
}

/// Why a file over what may be sent of its kind is not taken.
pub fn too_large(name: &str, kind: media::Kind) -> String {
    over_limit(name, Kind::Media(kind))
}

fn over_limit(name: &str, kind: Kind) -> String {
    let limit = match kind {
        Kind::Media(_) => format!("{} MB", media::MOST_KEPT / 1_000_000),
        _ => format!("{} MB", kind.limit() / MIB),
    };
    t_with(
        "drift.composer.fileTooLarge",
        &[("filename", name), ("limit", &limit), ("kind", kind.name())],
    )
}

/// What a chip says of audio or video: how long it is and how large.
fn played(size: usize, millis: Option<u64>) -> String {
    let length = millis.map(|millis| process_span(i64::try_from(millis).unwrap_or(i64::MAX)));
    let parts = length.into_iter().chain([size_label(size)]);
    parts.collect::<Vec<_>>().join(" \u{b7} ")
}

/// The first lines of a text, shown when its chip is pointed at.
fn beginning(kind: Kind, bytes: &[u8]) -> String {
    const LINES: usize = 8;
    const LETTERS: usize = 400;
    if !matches!(kind, Kind::Text | Kind::Table) {
        return String::new();
    }
    let text = std::str::from_utf8(bytes).unwrap_or_default().trim();
    let lines: Vec<&str> = text.lines().take(LINES).collect();
    lines.join("\n").chars().take(LETTERS).collect()
}

/// What a file's chip says of its contents, and the first page of a PDF.
fn look_inside(kind: Kind, mime: &str, bytes: &[u8]) -> (String, Option<Arc<Image>>) {
    const COVER: u32 = 96;
    let size = || size_label(bytes.len());
    let text = std::str::from_utf8(bytes).unwrap_or_default();
    match kind {
        Kind::Image | Kind::Media(_) => (size(), None),
        Kind::Text => {
            let lines = text.lines().count().to_string();
            (t_with("drift.attachment.lines", &[("count", &lines)]), None)
        }
        Kind::Table => {
            let between = if mime == "text/csv" { ',' } else { '\t' };
            let (rows, columns) = table_size(text, between);
            let counts = [("rows", &*rows.to_string()), ("columns", &*columns.to_string())];
            (t_with("drift.attachment.table", &counts), None)
        }
        Kind::Pdf => match crate::pdf::open(bytes) {
            Ok((document, pages)) => {
                let cover = crate::pdf::page(&document, 0, COVER).ok();
                let cover = cover.map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png)));
                let pages = pages.to_string();
                (t_with("drift.attachment.pages", &[("count", &pages)]), cover)
            }
            Err(_) => (size(), None),
        },
    }
}

/// A table's rows and its widest row's columns; a quoted cell may hold separators and line breaks.
fn table_size(text: &str, between: char) -> (usize, usize) {
    let (mut rows, mut widest, mut columns) = (0, 0, 0);
    let (mut quoted, mut empty) = (false, true);
    for letter in text.chars().chain(['\n']) {
        match letter {
            '"' => quoted = !quoted,
            '\n' if !quoted => {
                if !empty {
                    rows += 1;
                    widest = widest.max(columns + 1);
                }
                (columns, empty) = (0, true);
                continue;
            }
            letter if letter == between && !quoted => columns += 1,
            '\r' => continue,
            _ => {}
        }
        empty = false;
    }
    (rows, widest)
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
    if let Some(found) = media::probe::probe(&mut std::io::Cursor::new(bytes))
        && let Some(kind) = media::Kind::of(found.mime)
    {
        return Ok((Kind::Media(kind), found.mime, None));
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

/// What a file is, for a page that takes any.
pub fn mime(name: &str, bytes: &[u8]) -> &'static str {
    kind(name, bytes).map_or("application/octet-stream", |(_, mime, _)| mime)
}

/// Audio or video the engine reads from where it is, however large; none for anything else.
#[cfg(not(target_family = "wasm"))]
fn in_place(id: u64, name: &str, path: &std::path::Path) -> Option<Staged> {
    let mut file = std::fs::File::open(path).ok()?;
    let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
    let found = media::probe::probe(&mut file)?;
    let path = path
        .to_str()
        .filter(|path| !path.starts_with(r"\\"))?
        .replace('\\', "/");
    Some(Staged {
        id,
        name: name.to_string(),
        mime: found.mime.into(),
        size,
        url: format!("file:///{}", crate::mention::encoded(path.trim_start_matches('/'))),
        thumbnail: None,
        cover: None,
        detail: played(size, found.millis),
        beginning: String::new(),
        millis: found.millis,
    })
}

/// A page is told no paths.
#[cfg(target_family = "wasm")]
fn in_place(_: u64, _: &str, _: &std::path::Path) -> Option<Staged> {
    None
}

/// A file the user gave, made ready to send; `here` when the engine can read this computer's files.
fn given(id: u64, file: File, here: bool) -> Result<Staged, String> {
    let placed = file
        .path
        .filter(|_| here)
        .and_then(|path| in_place(id, &file.name, &path));
    match placed {
        Some(staged) => Ok(staged),
        None => prepare(id, file.name, file.bytes?),
    }
}

/// A file made ready to send, or why it cannot be.
fn prepare(id: u64, name: String, bytes: Vec<u8>) -> Result<Staged, String> {
    let (kind, mime, format) = kind(&name, &bytes)?;
    if bytes.len() > kind.limit() {
        return Err(over_limit(&name, kind));
    }
    let millis = match kind {
        Kind::Media(_) => media::probe::probe(&mut std::io::Cursor::new(&bytes)).and_then(|found| found.millis),
        _ => None,
    };
    let url = format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    );
    let (detail, cover) = match kind {
        Kind::Media(_) => (played(bytes.len(), millis), None),
        _ => look_inside(kind, mime, &bytes),
    };
    let beginning = beginning(kind, &bytes);
    Ok(Staged {
        id,
        detail,
        beginning,
        cover,
        size: bytes.len(),
        mime: mime.into(),
        thumbnail: format.map(|format| Arc::new(Image::from_bytes(format, bytes))),
        name,
        url,
        millis,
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
        let here = !self.host.elsewhere();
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
                    .map(|(file, id)| given(id, file, here))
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
                // The same file given twice goes once.
                Ok(file) if self.attachments.iter().any(|staged| staged.url == file.url) => {}
                Ok(file) => self.attachments.push(file),
                Err(why) => refused.push(why),
            }
        }
        if !refused.is_empty() {
            self.fail_with(refused.join(" "), cx);
        }
        cx.notify();
    }

    /// Why each staged audio or video file goes to the chosen model as its path, by the file. The newest get the room
    /// there is, as in the engine's request.
    fn by_path(&self, cx: &Context<Self>) -> HashMap<u64, String> {
        let choice = self.choice(self.open_session(cx).as_deref());
        let Some(model) = choice.model.and_then(|chosen| {
            let provider = self.providers.iter().find(|provider| provider.id == chosen.provider)?;
            provider.models.get(&chosen.model)
        }) else {
            return HashMap::new();
        };
        let mut carried = Carried::default();
        carried.data = self.attachments.iter().filter_map(Staged::pictured).sum();
        let played = self.attachments.iter().rev().filter(|file| file.facts().is_some());
        played
            .filter_map(|file| {
                let refusal = model.take_media(file.facts()?, &mut carried).err()?;
                Some((file.id, file.why(refusal, model)))
            })
            .collect()
    }

    fn unstage(&mut self, id: u64, cx: &mut Context<Self>) {
        self.attachments.retain(|file| file.id != id);
        cx.notify();
    }
}

impl Staged {
    /// The file as a part of the prompt it goes with.
    pub fn part(&self) -> Part {
        Part::File {
            mime: self.mime.clone(),
            name: self.name.clone(),
            url: self.url.clone(),
            path: None,
            image: None,
            media: None,
        }
    }

    /// What a model's limits on audio and video look at; none for any other file.
    fn facts(&self) -> Option<Facts<'_>> {
        media::Kind::of(&self.mime)?;
        Some(Facts {
            mime: &self.mime,
            size: self.size as u64,
            millis: self.millis,
        })
    }

    /// What a picture or PDF takes of the room audio and video share.
    fn pictured(&self) -> Option<u64> {
        let sent = self.mime.starts_with("image/") || self.mime == "application/pdf";
        sent.then(|| media::encoded(self.size as u64))
    }

    /// Why `model` gets its path and not the file.
    fn why(&self, refusal: Refusal, model: &Model) -> String {
        let kind = match media::Kind::of(&self.mime) {
            Some(media::Kind::Audio) => t("drift.attachment.kind.audio"),
            _ => t("drift.attachment.kind.video"),
        };
        let unsupported = |kind: &str| {
            let words = [("model", &*model.name), ("kind", kind), ("filename", &*self.name)];
            t_with("drift.composer.modelUnsupported", &words)
        };
        let over = |limit: &str| {
            let words = [("filename", &*self.name), ("limit", limit), ("kind", kind)];
            t_with("drift.composer.fileTooLarge", &words)
        };
        let why = match refusal {
            Refusal::Kind => Some(unsupported(kind)),
            Refusal::Format => {
                let format = self.mime.rsplit(['/', '-']).next().unwrap_or_default();
                Some(unsupported(&format.to_uppercase()))
            }
            Refusal::Size(most) => Some(over(&format!("{} MB", most / 1_000_000))),
            Refusal::Length(most) => Some(over(&process_span(most as i64 * 1000))),
            Refusal::UnknownLength | Refusal::Room | Refusal::Context | Refusal::Refused => None,
        };
        let path = t("drift.attachment.byPath.hint").to_string();
        why.into_iter().chain([path]).collect::<Vec<_>>().join("\n")
    }

    /// How much of a request it takes.
    pub fn weight(&self) -> usize {
        self.url.len()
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
        .overflow_hidden()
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
fn chip(file: &Staged, by_path: Option<&String>, cx: &mut Context<Shell>) -> AnyElement {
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
                .child(match by_path {
                    Some(_) => format!("{} \u{b7} {}", file.detail, t("drift.attachment.byPath")),
                    None => file.detail.clone(),
                }),
        );
    let chip = div()
        .id(SharedString::from(format!("staged-{}", file.id)))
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
        .child(match &file.cover {
            Some(cover) => div()
                .w(px(32.))
                .h(px(40.))
                .flex_shrink_0()
                .overflow_hidden()
                .rounded(corner_px(3.))
                .child(img(cover.clone()).size_full().object_fit(ObjectFit::Cover))
                .into_any_element(),
            None => crate::filetype::icon(&file.name, 18.).into_any_element(),
        })
        .child(about)
        .child(
            unstage(file.id, cx)
                .rounded(corner_px(4.))
                .hover(|button| button.bg(color::hover())),
        );
    let more = by_path.unwrap_or(&file.beginning);
    let hint = match more.is_empty() {
        true => file.name.clone(),
        false => format!("{}\n\n{more}", file.name),
    };
    control::hinted(chip, hint).into_any_element()
}

/// The staged files over the text box, pictures as themselves and the rest by name.
pub fn chips(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if shell.attachments.is_empty() && shell.comments.is_empty() {
        return None;
    }
    let comments = crate::comments::chips(shell, cx);
    let by_path = shell.by_path(cx);
    let files = shell.attachments.iter().map(|file| match &file.thumbnail {
        Some(image) => picture(file, image, cx),
        None => chip(file, by_path.get(&file.id), cx),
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
    use drift_types::media::{self, Refusal};

    use super::{Kind, given, kind, table_size};
    use crate::host::files::File;

    #[test]
    fn a_table_is_counted_past_its_quotes_and_blank_lines() {
        assert_eq!(table_size("a,b,c\n1,\"x,\ny\",3\n\n4,5,6", ','), (3, 3));
        assert_eq!(table_size("one\ttwo\r\n", '\t'), (1, 2));
        assert_eq!(table_size("", ','), (0, 0));
    }

    #[test]
    fn audio_goes_by_its_path_where_the_engine_is_here_and_as_data_elsewhere() {
        let sound = include_bytes!("../../drift-types/src/media/probe/samples/sound.wav");
        assert!(matches!(
            kind("memo.txt", sound),
            Ok((Kind::Media(media::Kind::Audio), "audio/wav", _))
        ));

        let folder = std::env::temp_dir().join(format!("drift-attach-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("my memo.wav");
        std::fs::write(&path, sound).unwrap();
        let file = || File {
            name: "my memo.wav".into(),
            bytes: Ok(sound.to_vec()),
            path: Some(path.clone()),
        };

        let here = given(1, file(), true).unwrap();
        assert!(
            here.url.starts_with("file:///") && here.url.ends_with("/my%20memo.wav"),
            "{}",
            here.url
        );
        let elsewhere = given(1, file(), false).unwrap();
        assert!(elsewhere.url.starts_with("data:audio/wav;base64,"));
        assert_eq!((here.millis, elsewhere.millis), (Some(2000), Some(2000)));
        std::fs::remove_dir_all(folder).ok();

        let model = serde_json::from_str(r#"{ "id": "m", "name": "Claude" }"#).unwrap();
        let why = here.why(Refusal::Size(20_000_000), &model);
        assert!(why.contains("20 MB") && why.lines().count() == 2, "{why}");
    }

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

//! A file a reply linked to, shown over the window: Markdown read, code with its lines, a table, a picture or a
//! PDF's pages. HTML shows as a still page or as source, and opens live in the conversation's browser; audio and video open in the system's
//! own player.

use std::path::PathBuf;

use gpui_kit::component::input::{Editor, EditorState, Position, TabSize};
use gpui_kit::component::text::TextView;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, Image, ImageFormat,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, relative, svg,
};

use crate::app::Shell;
use crate::design::{Cut as _, color, control, corner_px, icon_px, px, text_px, type_};
use crate::engine::{Client, Error};
use crate::i18n::{t, t_with};
use crate::links::Link;
use crate::named::Place;
use crate::page::PageView;
use crate::viewer::ImageViewer;

const MIB: u64 = 1024 * 1024;
/// A table shows this many rows and columns at most.
const ROWS: usize = 200;
const COLUMNS: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Markdown,
    Pdf,
    Image,
    Text,
    Table,
    Audio,
    Video,
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::Markdown,
        Self::Pdf,
        Self::Image,
        Self::Text,
        Self::Table,
        Self::Audio,
        Self::Video,
    ];

    /// The kind's name in the dictionary's keys and the preferences.
    pub fn key(self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::Pdf => "pdf",
            Self::Image => "image",
            Self::Text => "text",
            Self::Table => "table",
            Self::Audio => "audio",
            Self::Video => "video",
        }
    }
}

const IMAGES: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "ico", "svg", "tif", "tiff",
];
const TEXT: &str = "txt text log json jsonc jsonl ndjson yaml yml toml ini cfg conf config xml html htm xhtml css scss \
    sass less js jsx mjs cjs ts tsx mts cts vue svelte astro c h cc cpp cxx hpp hxx cs fs fsx vb java kt kts scala sc go \
    rs py pyi pyw rb erb php phtml swift m mm sh bash zsh fish ps1 psm1 psd1 bat cmd lua pl pm r rmd sql graphql gql \
    proto prisma ex exs erl hrl clj cljs cljc edn lisp el hs lhs ml mli nim zig v sv vhd vhdl tex bib rst adoc asciidoc \
    org diff patch properties gradle cmake make mk dockerfile gitignore gitattributes gitmodules editorconfig npmrc nvmrc \
    lock srt vtt ipynb wgsl glsl hlsl slang";
/// Files known by name alone, read as text.
const TEXT_NAMES: &[&str] = &[
    "readme",
    "license",
    "licence",
    "copying",
    "authors",
    "changelog",
    "notice",
    "makefile",
    "gnumakefile",
    "dockerfile",
    "containerfile",
    "gemfile",
    "rakefile",
    "procfile",
    "justfile",
    ".env",
    ".gitignore",
    ".gitattributes",
    ".gitmodules",
    ".gitconfig",
    ".dockerignore",
    ".editorconfig",
    ".npmrc",
    ".nvmrc",
    ".node-version",
    ".python-version",
    ".bashrc",
    ".zshrc",
    ".profile",
    ".prettierrc",
    ".eslintrc",
];

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase()
}

/// How a file is previewed, by its name alone; `None` for one that opens in the editor.
pub fn kind(path: &str) -> Option<Kind> {
    let name = file_name(path);
    if TEXT_NAMES.contains(&name.as_str()) || name.starts_with(".env.") {
        return Some(Kind::Text);
    }
    let extension = name.rsplit_once('.')?.1;
    Some(match extension {
        "md" | "markdown" | "mdown" => Kind::Markdown,
        "pdf" => Kind::Pdf,
        "csv" | "tsv" => Kind::Table,
        "mp3" | "wav" | "ogg" | "oga" | "m4a" | "aac" | "flac" | "opus" | "aif" | "aiff" => Kind::Audio,
        "mp4" | "m4v" | "webm" | "ogv" | "mov" => Kind::Video,
        _ if IMAGES.contains(&extension) => Kind::Image,
        _ if TEXT.split_whitespace().any(|known| known == extension) => Kind::Text,
        _ => return None,
    })
}

pub fn limit(kind: Kind) -> u64 {
    match kind {
        Kind::Markdown | Kind::Text => 2 * MIB,
        Kind::Table => 5 * MIB,
        Kind::Image => 10 * MIB,
        Kind::Pdf | Kind::Audio => 20 * MIB,
        Kind::Video => 40 * MIB,
    }
}

pub fn image_format(path: &str) -> Option<ImageFormat> {
    Some(match file_name(path).rsplit_once('.')?.1 {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" | "jfif" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        "ico" => ImageFormat::Ico,
        "svg" => ImageFormat::Svg,
        "tif" | "tiff" => ImageFormat::Tiff,
        _ => return None,
    })
}

/// The first rows of a CSV or TSV file, and whether there were more rows or columns.
pub fn table(text: &str, delimiter: char) -> (Vec<Vec<String>>, bool) {
    let (mut rows, mut row, mut field) = (Vec::new(), Vec::new(), String::new());
    let (mut quoted, mut truncated) = (false, false);
    let mut letters = text.chars().peekable();
    let cell = |row: &mut Vec<String>, field: &mut String, truncated: &mut bool| match row.len() < COLUMNS {
        true => row.push(std::mem::take(field)),
        false => {
            *truncated = true;
            field.clear();
        }
    };
    while let Some(letter) = letters.next() {
        match letter {
            '"' if quoted && letters.peek() == Some(&'"') => {
                field.push('"');
                letters.next();
            }
            '"' => quoted = !quoted,
            _ if !quoted && letter == delimiter => cell(&mut row, &mut field, &mut truncated),
            '\n' | '\r' if !quoted => {
                if letter == '\r' && letters.peek() == Some(&'\n') {
                    letters.next();
                }
                cell(&mut row, &mut field, &mut truncated);
                rows.push(std::mem::take(&mut row));
                if rows.len() >= ROWS {
                    return (rows, truncated || letters.peek().is_some());
                }
            }
            _ => field.push(letter),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        cell(&mut row, &mut field, &mut truncated);
        rows.push(row);
    }
    (rows, truncated)
}

/// A file read for a preview: its text, or its bytes for a picture or a PDF.
enum Read {
    Text(String),
    Bytes(Vec<u8>),
}

async fn read(client: &Client, path: &str, kind: Kind) -> Result<Read, String> {
    let bytes = client.file(path, limit(kind)).await.map_err(|error| match error {
        Error::Refused { code, .. } if code == "too_large" => t("drift.preview.tooLarge").to_string(),
        error => error.to_string(),
    })?;
    if matches!(kind, Kind::Image | Kind::Pdf) {
        return Ok(Read::Bytes(bytes));
    }
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => Ok(Read::Text(text)),
        _ => Err(t("drift.preview.unsupported").into()),
    }
}

enum Body {
    Loading,
    Failed(String),
    Markdown(SharedString, Place),
    Code(Entity<EditorState>),
    Html {
        page: Entity<PageView>,
        source: Entity<EditorState>,
        /// The source shows in place of the page.
        reading: bool,
    },
    Table {
        rows: Vec<Vec<String>>,
        truncated: bool,
    },
    Image(Entity<ImageViewer>),
    Pdf(Entity<crate::pdf::PdfView>),
}

pub struct Preview {
    path: PathBuf,
    line: Option<u32>,
    kind: Kind,
    body: Body,
    focus: FocusHandle,
}

/// Whether a click is one that follows a link: the main or middle button, a key, or a tap.
pub fn follows(event: &ClickEvent) -> bool {
    match event {
        ClickEvent::Mouse(click) => matches!(click.up.button, MouseButton::Left | MouseButton::Middle),
        _ => true,
    }
}

impl Shell {
    /// The open conversation's workspace folder.
    pub fn workspace_root(&self, cx: &App) -> Option<PathBuf> {
        let session = self.transcript.read(cx).session_id()?;
        let workspace = &self.session(session)?.workspace_id;
        let entry = self.workspaces.iter().find(|entry| &entry.info.id == workspace)?;
        Some(PathBuf::from(&entry.info.path))
    }

    /// Follows a link a reply wrote, a relative file from `base`, else the workspace.
    pub fn follow_link(&mut self, raw: &str, base: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.rest_wheel(cx);
        match crate::links::classify(raw) {
            Link::External(url) => cx.open_url(&url),
            Link::File { path, line } => {
                let named = PathBuf::from(&path);
                let resolved = match crate::links::whole(&path) {
                    true => Some(named),
                    false => {
                        let direct = base.or_else(|| self.workspace_root(cx)).map(|root| root.join(&path));
                        let here = !self.host.elsewhere();
                        let touched = direct.as_ref().is_none_or(|direct| !here || !direct.exists());
                        let touched = touched.then(|| self.transcript.read(cx).touched(&path)).flatten();
                        touched.or(direct)
                    }
                };
                if let Some(resolved) = resolved {
                    self.preview_file(resolved, line, window, cx);
                }
            }
            Link::Ignored => {}
        }
    }

    /// Opens a file with whatever the system has for it, where the file is on this computer.
    pub fn open_outside(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        match self.host.elsewhere() {
            true => self.fail_with(t("drift.files.elsewhere").into(), cx),
            false => cx.open_with_system(path),
        }
    }

    /// Previews a file when its kind has a preview, else opens it in the editor.
    pub fn preview_file(&mut self, path: PathBuf, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        let look = &self.prefs.look;
        let Some(kind) = kind(&path.to_string_lossy()).filter(|kind| look.shows(*kind)) else {
            return self.open_file(&path.to_string_lossy(), line, cx);
        };
        if matches!(kind, Kind::Audio | Kind::Video) {
            return self.open_outside(&path, cx);
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.preview = Some(Preview {
            path,
            line,
            kind,
            body: Body::Loading,
            focus,
        });
        self.load_preview(window, cx);
    }

    fn load_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = self.preview.as_mut() else {
            return;
        };
        preview.body = Body::Loading;
        let (path, kind) = (preview.path.clone(), preview.kind);
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let read = read(&client, &path.to_string_lossy(), kind).await;
            this.update_in(cx, |this, window, cx| {
                if this.preview.as_ref().is_some_and(|preview| preview.path == path) {
                    this.show_preview(read, window, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn show_preview(&mut self, read: Result<Read, String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = self.preview.as_mut() else {
            return;
        };
        let path = preview.path.to_string_lossy().into_owned();
        preview.body = match (read, preview.kind) {
            (Err(error), _) => Body::Failed(error),
            (Ok(Read::Text(text)), Kind::Markdown) => {
                let folder = crate::links::folder(&path).to_string();
                let place = Place::new(self.client.clone(), Some(folder));
                Body::Markdown(text.into(), place.shown(self.prefs.look.shows(Kind::Image)))
            }
            (Ok(Read::Text(text)), Kind::Table) => {
                let delimiter = if path.to_lowercase().ends_with(".tsv") {
                    '\t'
                } else {
                    ','
                };
                let (rows, truncated) = table(&text, delimiter);
                Body::Table { rows, truncated }
            }
            (Ok(Read::Text(text)), _) if html(&path) => {
                let (client, file) = (self.client.clone(), preview.path.clone());
                Body::Html {
                    page: cx.new(|cx| PageView::new(client, file, window, cx)),
                    source: code_state(&path, text, preview.line, window, cx),
                    reading: false,
                }
            }
            (Ok(Read::Text(text)), _) => Body::Code(code_state(&path, text, preview.line, window, cx)),
            (Ok(Read::Bytes(bytes)), Kind::Pdf) => {
                Body::Pdf(cx.new(|cx| crate::pdf::PdfView::new(file_name_as_written(&path).into(), bytes, window, cx)))
            }
            (Ok(Read::Bytes(bytes)), _) => return self.decode_preview(path, bytes, window, cx),
        };
        cx.notify();
    }

    fn decode_preview(&mut self, path: String, bytes: Vec<u8>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(format) = image_format(&path) else {
            return self.fail_preview(t("drift.preview.unsupported").into(), cx);
        };
        let renderer = cx.svg_renderer();
        let decoding = cx
            .background_executor()
            .spawn(async move { Image::from_bytes(format, bytes).to_image_data(renderer) });
        cx.spawn_in(window, async move |this, cx| {
            let decoded = decoding.await;
            this.update(cx, |this, cx| match decoded {
                Ok(image) => {
                    let name = file_name(&path);
                    let viewer = cx.new(|cx| ImageViewer::new(image, name.into(), false, cx));
                    if let Some(preview) = this.preview.as_mut() {
                        preview.body = Body::Image(viewer);
                    }
                    cx.notify();
                }
                Err(_) => this.fail_preview(t("drift.preview.mediaError").into(), cx),
            })
            .ok();
        })
        .detach();
    }

    fn fail_preview(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(preview) = self.preview.as_mut() {
            preview.body = Body::Failed(error);
        }
        cx.notify();
    }

    pub fn close_preview(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.preview.take() else {
            return;
        };
        match preview.body {
            Body::Image(viewer) => {
                let image = viewer.read(cx).image().clone();
                cx.defer(move |cx| cx.drop_image(image, None));
            }
            Body::Pdf(view) => view.update(cx, |view, cx| view.let_go(cx)),
            Body::Html { page, .. } => page.update(cx, |page, cx| page.let_go(cx)),
            _ => {}
        }
        cx.notify();
    }

    /// Shows an HTML file's source, or its page again.
    fn read_source(&mut self, source: bool, cx: &mut Context<Self>) {
        if let Some(Preview {
            body: Body::Html { reading, .. },
            ..
        }) = &mut self.preview
        {
            *reading = source;
            cx.notify();
        }
    }

    /// Shows an HTML file in the conversation's browser, where its page runs as it would anywhere.
    fn browse_preview(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = &self.preview else {
            return;
        };
        let url = format!(
            "file:///{}",
            preview
                .path
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        self.close_preview(cx);
        self.browse_to(url, cx);
    }

    pub fn render_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let preview = self.preview.as_ref()?;
        let card = div()
            .id("preview-card")
            .occlude()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(1152.))
            .h(relative(0.9))
            .max_h(px(1000.))
            .overflow_hidden()
            .rounded(corner_px(12.))
            .border_1()
            .border_color(color::edge())
            .bg(color::bg())
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.preview_header(preview, cx))
            .child(self.preview_body(preview, cx));
        Some(
            div()
                .id("preview")
                .track_focus(&preview.focus)
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .bg(gpui_kit::black().opacity(0.65))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|shell, _, _, cx| shell.close_preview(cx)),
                )
                .on_key_down(cx.listener(|shell, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        shell.close_preview(cx);
                        cx.stop_propagation();
                    }
                }))
                .child(card)
                .into_any_element(),
        )
    }

    fn preview_header(&self, preview: &Preview, cx: &mut Context<Self>) -> AnyElement {
        let path = preview.path.to_string_lossy().into_owned();
        let reading = match &preview.body {
            Body::Html { reading, .. } => Some(*reading),
            _ => None,
        };
        let line = preview.line;
        let opened = path.clone();
        let text_button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .rounded(corner_px(6.))
                .px(px(8.))
                .py(px(4.))
                .cursor_pointer()
                .text_size(text_px(12.))
                .text_color(color::ink_muted())
                .hover(|button| button.bg(color::hover()).text_color(color::ink()))
                .child(t(label))
        };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(color::edge())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(text_px(14.))
                            .cut(file_name_as_written(&path)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(text_px(11.))
                            .text_color(color::ink_faint())
                            .cut(path.clone()),
                    ),
            )
            .when_some(reading, |header, reading| {
                let tab = |id, label, source: bool| {
                    text_button(id, label)
                        .when(source == reading, |tab| {
                            tab.bg(color::raised()).text_color(color::ink())
                        })
                        .on_click(cx.listener(move |shell, _, _, cx| shell.read_source(source, cx)))
                };
                header
                    .child(tab("preview-page-tab", "drift.preview.htmlRendered", false))
                    .child(tab("preview-source-tab", "drift.preview.htmlSource", true))
                    .child(
                        text_button("preview-browse", "drift.preview.openBrowser")
                            .on_click(cx.listener(|shell, _, _, cx| shell.browse_preview(cx))),
                    )
            })
            .child(
                text_button("preview-editor", "drift.preview.openEditor")
                    .on_click(cx.listener(move |shell, _, _, cx| shell.open_file(&opened, line, cx))),
            )
            .child(
                control::hinted(
                    div()
                        .id("preview-close")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .rounded(corner_px(6.))
                        .cursor_pointer()
                        .hover(|button| button.bg(color::hover()))
                        .child(
                            svg()
                                .path("icons/x.svg")
                                .size(icon_px(16.))
                                .text_color(color::ink_muted()),
                        ),
                    t("common.close"),
                )
                .on_click(cx.listener(|shell, _, _, cx| shell.close_preview(cx))),
            )
            .into_any_element()
    }

    fn preview_body(&self, preview: &Preview, cx: &mut Context<Self>) -> AnyElement {
        let note = |text: String| {
            div()
                .m_auto()
                .p(px(24.))
                .text_size(text_px(14.))
                .text_color(color::ink_muted())
                .child(text)
        };
        match &preview.body {
            Body::Loading => note(t("drift.preview.loading").into()).into_any_element(),
            Body::Failed(error) => div()
                .m_auto()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(16.))
                .child(note(error.clone()))
                .child(
                    div()
                        .id("preview-retry")
                        .rounded(corner_px(6.))
                        .border_1()
                        .border_color(color::edge())
                        .px(px(12.))
                        .py(px(6.))
                        .cursor_pointer()
                        .text_size(text_px(12.))
                        .hover(|button| button.bg(color::hover()))
                        .child(t("drift.preview.retry"))
                        .on_click(cx.listener(|shell, _, window, cx| shell.load_preview(window, cx))),
                )
                .into_any_element(),
            Body::Markdown(text, place) => self.preview_markdown(preview, text.clone(), place.clone(), cx),
            Body::Code(state) => code_view(state),
            Body::Html {
                page, reading: false, ..
            } => div().flex_1().min_h_0().child(page.clone()).into_any_element(),
            Body::Html { source, .. } => code_view(source),
            Body::Table { rows, truncated } => table_view(rows, *truncated),
            Body::Image(viewer) => div().flex_1().min_h_0().child(viewer.clone()).into_any_element(),
            Body::Pdf(view) => div().flex_1().min_h_0().child(view.clone()).into_any_element(),
        }
    }

    fn preview_markdown(
        &self,
        preview: &Preview,
        text: SharedString,
        place: Place,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let base = Some(PathBuf::from(crate::links::folder(&preview.path.to_string_lossy())));
        let shell = cx.weak_entity();
        let follow = move |url: &SharedString, event: &ClickEvent, window: &mut Window, cx: &mut App| {
            if !follows(event) {
                return;
            }
            let (url, base) = (url.to_string(), base.clone());
            shell
                .update(cx, |shell, cx| shell.follow_link(&url, base, window, cx))
                .ok();
        };
        div()
            .id("preview-markdown")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(32.))
            .py(px(20.))
            .child(
                div().mx_auto().max_w(px(896.)).text_size(text_px(14.)).child(
                    TextView::markdown("preview-markdown-text", crate::prose::document(&text))
                        .style(self.transcript.read(cx).style.clone())
                        .selectable(true)
                        .image_source(move |address| place.source(address))
                        .on_link_click(follow),
                ),
            )
            .into_any_element()
    }
}

/// The file's name as its path spells it.
fn file_name_as_written(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

fn html(path: &str) -> bool {
    matches!(file_name(path).rsplit_once('.'), Some((_, "html" | "htm")))
}

fn code_view(state: &Entity<EditorState>) -> AnyElement {
    div()
        .flex_1()
        .min_h_0()
        .p(px(12.))
        .font_family(type_::code_font())
        .text_size(text_px(13.))
        .child(Editor::new(state).readonly(true).bordered(false).h_full())
        .into_any_element()
}

fn code_state(path: &str, text: String, line: Option<u32>, window: &mut Window, cx: &mut App) -> Entity<EditorState> {
    let language = file_name(path)
        .rsplit_once('.')
        .map_or_else(|| "text".to_string(), |(_, ext)| ext.to_string());
    let code = crate::design::type_::code();
    cx.new(|cx| {
        let mut state = EditorState::new(window, cx)
            .language(language)
            .line_number(true)
            .searchable(true)
            .tab_size(TabSize {
                tab_size: usize::from(code.tab_width),
                hard_tabs: false,
            })
            .soft_wrap(code.word_wrap);
        state.set_value(text, window, cx);
        if let Some(line) = line {
            state.set_cursor_position(Position::new(line.saturating_sub(1), 0), window, cx);
        }
        state
    })
}

fn table_view(rows: &[Vec<String>], truncated: bool) -> AnyElement {
    let rows = rows.iter().enumerate().map(|(index, row)| {
        div()
            .flex()
            .when(index == 0, |line| {
                line.bg(color::raised()).font_weight(gpui_kit::FontWeight::MEDIUM)
            })
            .children(row.iter().map(|cell| {
                div()
                    .flex_shrink_0()
                    .w(px(160.))
                    .border_1()
                    .border_color(color::edge())
                    .px(px(12.))
                    .py(px(8.))
                    .child(cell.clone())
            }))
    });
    let table = div()
        .id("preview-table")
        .min_h_0()
        .flex()
        .items_start()
        .overflow_scroll()
        .p(px(16.))
        .text_size(text_px(12.))
        .child(
            crate::wheel::wide()
                .items_start()
                .when(truncated, |view| {
                    view.child(
                        div()
                            .mb(px(12.))
                            .text_color(color::ink_muted())
                            .child(t_with("drift.preview.tableTruncated", &[("rows", &ROWS.to_string())])),
                    )
                })
                .children(rows),
        );
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(crate::wheel::barred(table))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Kind, kind, table};

    #[test]
    fn files_are_previewed_by_name() {
        assert_eq!(kind("docs/Guide.MD"), Some(Kind::Markdown));
        assert_eq!(kind("C:\\a\\Makefile"), Some(Kind::Text));
        assert_eq!(kind("a/.env.local"), Some(Kind::Text));
        assert_eq!(kind("shot.png"), Some(Kind::Image));
        assert_eq!(kind("data.tsv"), Some(Kind::Table));
        assert_eq!(kind("app.exe"), None);
    }

    #[test]
    fn quoted_fields_keep_their_commas_and_quotes() {
        let (rows, truncated) = table("a,\"b, \"\"c\"\"\"\r\n1,2\n", ',');
        assert_eq!(rows, [vec!["a", "b, \"c\""], vec!["1", "2"]]);
        assert!(!truncated);
    }

    #[test]
    fn a_long_table_stops_at_its_row_limit() {
        let text = "x\n".repeat(super::ROWS + 5);
        let (rows, truncated) = table(&text, ',');
        assert_eq!(rows.len(), super::ROWS);
        assert!(truncated);
    }
}

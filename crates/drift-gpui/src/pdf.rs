//! A PDF's pages, one at a time, drawn by Windows' own PDF renderer and looked at in the image viewer.

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, Entity, Image, ImageFormat, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
    svg,
};

use crate::design::{color, control};
use crate::i18n::{t, t_with};
use crate::viewer::ImageViewer;

/// Pages are drawn this many pixels wide, enough to read zoomed in twice on most screens.
const PAGE_WIDTH: u32 = 1800;

#[cfg(windows)]
mod native {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

    pub struct Document(PdfDocument);

    fn ready() {
        // SAFETY: joining the thread's multithreaded apartment has no preconditions; one it already joined says so.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    }

    pub fn open(bytes: &[u8]) -> windows::core::Result<(Document, u32)> {
        ready();
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(bytes)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let document = PdfDocument::LoadFromStreamAsync(&stream)?.join()?;
        let pages = document.PageCount()?;
        Ok((Document(document), pages))
    }

    /// Page `index` as a PNG `width` pixels wide.
    pub fn page(document: &Document, index: u32, width: u32) -> windows::core::Result<Vec<u8>> {
        ready();
        let page = document.0.GetPage(index)?;
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(width)?;
        let out = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&out, &options)?.join()?;
        let size = out.Size()? as u32;
        let reader = DataReader::CreateDataReader(&out.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut png = vec![0; size as usize];
        reader.ReadBytes(&mut png)?;
        Ok(png)
    }
}

#[cfg(not(windows))]
mod native {
    pub struct Document;

    pub fn open(_: &[u8]) -> Result<(Document, u32), String> {
        Err("no PDF renderer on this platform".into())
    }

    pub fn page(_: &Document, _: u32, _: u32) -> Result<Vec<u8>, String> {
        Err("no PDF renderer on this platform".into())
    }
}

enum Shown {
    Loading,
    Failed,
    Page(Entity<ImageViewer>),
}

pub struct PdfView {
    /// The file's name, over each page.
    name: SharedString,
    document: Option<Arc<native::Document>>,
    pages: u32,
    page: u32,
    shown: Shown,
}

impl PdfView {
    pub fn new(name: SharedString, bytes: Vec<u8>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let opening = cx.background_executor().spawn(async move { native::open(&bytes).ok() });
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            this.update_in(cx, |this, window, cx| match opened {
                Some((document, pages)) if pages > 0 => {
                    this.document = Some(Arc::new(document));
                    this.pages = pages;
                    this.show(0, window, cx);
                }
                _ => {
                    this.shown = Shown::Failed;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        Self {
            name,
            document: None,
            pages: 0,
            page: 0,
            shown: Shown::Loading,
        }
    }

    fn show(&mut self, page: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        self.page = page;
        let renderer = cx.svg_renderer();
        let drawing = cx.background_executor().spawn(async move {
            let png = native::page(&document, page, PAGE_WIDTH).ok()?;
            Image::from_bytes(ImageFormat::Png, png).to_image_data(renderer).ok()
        });
        cx.spawn_in(window, async move |this, cx| {
            let drawn = drawing.await;
            this.update(cx, |this, cx| {
                if this.page != page {
                    return;
                }
                let name = this.name.clone();
                let next = match drawn {
                    Some(image) => Shown::Page(cx.new(|cx| ImageViewer::new(image, name, false, cx))),
                    None => Shown::Failed,
                };
                this.let_go(cx);
                this.shown = next;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Drops the page shown, as its pixels are not the window's to keep.
    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        if let Shown::Page(viewer) = std::mem::replace(&mut self.shown, Shown::Loading) {
            let image = viewer.read(cx).image().clone();
            cx.defer(move |cx| cx.drop_image(image, None));
        }
    }

    fn turn(&mut self, by: i64, window: &mut Window, cx: &mut Context<Self>) {
        let page = (i64::from(self.page) + by).clamp(0, i64::from(self.pages.max(1)) - 1) as u32;
        if page != self.page {
            self.show(page, window, cx);
        }
    }
}

impl Render for PdfView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, icon: &'static str, hint: &'static str, enabled: bool| {
            let button = div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(6.))
                .when(enabled, |button| {
                    button.cursor_pointer().hover(|button| button.bg(color::raised()))
                })
                .when(!enabled, |button| button.opacity(0.4))
                .child(svg().path(icon).size(px(14.)).text_color(color::ink_muted()));
            control::hinted(button, t(hint))
        };
        let pages = (self.pages > 1).then(|| {
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .py(px(6.))
                .border_b_1()
                .border_color(color::edge_soft())
                .text_size(px(12.))
                .text_color(color::ink_muted())
                .child(
                    button(
                        "pdf-previous",
                        "icons/chevron-left.svg",
                        "drift.preview.previous",
                        self.page > 0,
                    )
                    .on_click(cx.listener(|view, _, window, cx| view.turn(-1, window, cx))),
                )
                .child(t_with(
                    "drift.preview.page",
                    &[
                        ("page", &(self.page + 1).to_string()),
                        ("pages", &self.pages.to_string()),
                    ],
                ))
                .child(
                    button(
                        "pdf-next",
                        "icons/chevron-right.svg",
                        "drift.preview.next",
                        self.page + 1 < self.pages,
                    )
                    .on_click(cx.listener(|view, _, window, cx| view.turn(1, window, cx))),
                )
        });
        let note = |key: &'static str| {
            div()
                .m_auto()
                .p(px(24.))
                .text_size(px(14.))
                .text_color(color::ink_muted())
                .child(t(key))
                .into_any_element()
        };
        let body = match &self.shown {
            Shown::Loading => note("drift.preview.loading"),
            Shown::Failed => note("drift.preview.error"),
            Shown::Page(viewer) => div().flex_1().min_h_0().child(viewer.clone()).into_any_element(),
        };
        div().flex().flex_col().size_full().children(pages).child(body)
    }
}

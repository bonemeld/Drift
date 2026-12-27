//! Pictures Markdown names by where they are: a file beside the document or in the workspace, or one written into the
//! address itself. Files are read through the engine, which refuses a network share, and nothing is fetched from the web.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use gpui_kit::{App, Image, ImageCacheError, ImageSource, RenderImage, SharedUri};

use crate::engine::Client;
use crate::links::{Link, classify, whole};
use crate::preview::{Kind, image_format, limit};
use crate::transcript::picture::Pictures;

thread_local! {
    static KEPT: RefCell<Pictures> = RefCell::default();
    static OPENED: Cell<u64> = const { Cell::new(0) };
    static READ: Cell<u64> = const { Cell::new(0) };
}

/// How many pictures were read so far, each of which may have made its row taller.
pub fn read_so_far() -> u64 {
    READ.get()
}

/// Where a document's pictures are looked for.
#[derive(Clone)]
pub struct Place {
    client: Client,
    /// The folder a relative path starts from.
    folder: Option<String>,
    /// Told apart by when the document was opened, so that opening it again reads its files again.
    opened: u64,
    shown: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Wanted {
    File(String),
    Embedded(String),
}

/// What `address` names, or nothing for one that is not shown: a web address, a share, or no picture.
fn wanted(address: &str, folder: Option<&str>) -> Option<Wanted> {
    if address
        .get(..11)
        .is_some_and(|start| start.eq_ignore_ascii_case("data:image/"))
    {
        return Some(Wanted::Embedded(address.to_string()));
    }
    let Link::File { path, .. } = classify(address) else {
        return None;
    };
    image_format(&path)?;
    let path = match whole(&path) {
        true => path,
        false => format!("{}/{path}", folder?.trim_end_matches(['/', '\\'])),
    };
    let share = path.starts_with(['/', '\\']) && path[1..].starts_with(['/', '\\']);
    (!share).then_some(Wanted::File(path))
}

impl Place {
    pub fn new(client: Client, folder: Option<String>) -> Self {
        let opened = OPENED.get() + 1;
        OPENED.set(opened);
        Self {
            client,
            folder,
            opened,
            shown: true,
        }
    }

    pub fn within(self, folder: Option<String>) -> Self {
        Self { folder, ..self }
    }

    /// Shows pictures, or none as the user set.
    pub fn shown(self, shown: bool) -> Self {
        Self { shown, ..self }
    }

    pub fn source(&self, address: &SharedUri) -> ImageSource {
        let wanted = wanted(address, self.folder.as_deref()).filter(|_| self.shown);
        let (client, opened) = (self.client.clone(), self.opened);
        ImageSource::Custom(Arc::new(move |_, cx| match &wanted {
            Some(wanted) => drawn(&client, opened, wanted, cx),
            None => Some(Err(ImageCacheError::Asset("not shown".into()))),
        }))
    }
}

/// The picture once it is read; the first ask reads it.
fn drawn(
    client: &Client,
    opened: u64,
    wanted: &Wanted,
    cx: &mut App,
) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
    let key = match wanted {
        Wanted::File(path) => format!("{opened} {path}"),
        Wanted::Embedded(url) => url.clone(),
    };
    let asked = KEPT.with_borrow_mut(|kept| {
        if let Some(image) = kept.get(&key) {
            return Err(Some(Ok(image)));
        }
        if kept.missing(&key) {
            return Err(Some(Err(ImageCacheError::Asset("no such picture".into()))));
        }
        let asked = kept.take_wanted();
        if asked.is_empty() { Err(None) } else { Ok(kept.full()) }
    });
    let full = match asked {
        Ok(full) => full,
        Err(known) => return known,
    };
    let (client, wanted, renderer) = (client.clone(), wanted.clone(), cx.svg_renderer());
    cx.spawn(async move |cx| {
        let image = match full {
            true => None,
            false => read(&client, wanted).await,
        };
        let decoded = cx
            .background_executor()
            .spawn(async move { image?.to_image_data(renderer).ok() })
            .await;
        cx.update(|cx| {
            let dropped = KEPT.with_borrow_mut(|kept| {
                let dropped = kept.put(key, decoded);
                kept.next_frame();
                dropped
            });
            for image in dropped {
                cx.drop_image(image, None);
            }
            READ.set(READ.get() + 1);
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

async fn read(client: &Client, wanted: Wanted) -> Option<Image> {
    match wanted {
        Wanted::File(path) => {
            let bytes = client.file(&path, limit(Kind::Image)).await.ok()?;
            Some(Image::from_bytes(image_format(&path)?, bytes))
        }
        Wanted::Embedded(url) => crate::app::workspace_icon(&url).map(Arc::unwrap_or_clone),
    }
}

#[cfg(test)]
mod tests {
    use super::{Wanted, wanted};

    fn file(path: &str) -> Option<Wanted> {
        Some(Wanted::File(path.into()))
    }

    #[test]
    fn a_picture_is_found_beside_its_document() {
        let beside = |address: &str| wanted(address, Some("C:\\docs\\"));
        assert_eq!(beside("a.png"), file("C:\\docs/a.png"));
        assert_eq!(beside("sub/green%20one.PNG"), file("C:\\docs/sub/green one.PNG"));
        assert_eq!(beside("C:/other/a.svg"), file("C:/other/a.svg"));
        assert_eq!(beside("file:///C:/other/a.gif"), file("C:/other/a.gif"));
        assert_eq!(wanted("a.png", None), None);
    }

    #[test]
    fn shares_web_addresses_and_other_files_are_never_read() {
        for address in [
            r"\\server\share\a.png",
            "//server/share/a.png",
            "file:////server/share/a.png",
            "https://example.com/a.png",
            "notes.txt",
            "javascript:alert(1)",
        ] {
            assert_eq!(wanted(address, Some("C:/docs")), None, "{address}");
        }
    }
}

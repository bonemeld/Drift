//! The device's own files, through the browser: picked with its file input, saved as downloads. What Drift keeps goes
//! in the page's storage.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use gpui_kit::{App, Task};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, ClipboardEvent, DragEvent, Event, HtmlAnchorElement, HtmlInputElement, Storage, Url};

use crate::i18n::t_with;

/// A file the user gave the window, or why it could not be read.
pub struct File {
    pub name: String,
    pub bytes: Result<Vec<u8>, String>,
    /// Always none: a page is told no paths.
    pub path: Option<PathBuf>,
}

impl File {
    async fn read(file: web_sys::File) -> Self {
        let name = file.name();
        let bytes = JsFuture::from(file.array_buffer())
            .await
            .map(|buffer| js_sys::Uint8Array::new(&buffer).to_vec())
            .map_err(|_| t_with("drift.composer.fileReadFailed", &[("filename", &name)]));
        Self {
            name,
            bytes,
            path: None,
        }
    }
}

fn element<T: wasm_bindgen::JsCast>(tag: &str) -> Option<T> {
    let made = web_sys::window()?.document()?.create_element(tag).ok()?;
    made.dyn_into().ok()
}

/// Asks for files and reads them; none when the user thinks better of it.
pub fn pick(several: bool, cx: &App) -> Task<Vec<File>> {
    let (done, picked) = oneshot::channel();
    if let Some(input) = element::<HtmlInputElement>("input") {
        input.set_type("file");
        input.set_multiple(several);
        answer(&input, done);
        input.click();
    }
    cx.background_executor()
        .spawn(async move { picked.await.unwrap_or_default() })
}

/// Sends what `input` is given, or nothing when it is cancelled, to `done`.
fn answer(input: &HtmlInputElement, done: oneshot::Sender<Vec<File>>) {
    let done = Rc::new(RefCell::new(Some(done)));
    let given = input.clone();
    let heard = Closure::<dyn FnMut()>::new(move || {
        let Some(done) = done.borrow_mut().take() else { return };
        let files = listed(given.files());
        spawn_local(async move {
            done.send(read_all(files).await).ok();
        });
    });
    for event in ["change", "cancel"] {
        input
            .add_event_listener_with_callback(event, heard.as_ref().unchecked_ref())
            .ok();
    }
    // The browser owns it now, and lets it go with the input.
    heard.into_js_value();
}

fn listed(list: Option<web_sys::FileList>) -> Vec<web_sys::File> {
    list.iter()
        .flat_map(|list| (0..list.length()).filter_map(|index| list.get(index)))
        .collect()
}

async fn read_all(files: Vec<web_sys::File>) -> Vec<File> {
    let mut read = Vec::new();
    for file in files {
        read.push(File::read(file).await);
    }
    read
}

/// Sends the files dropped on the page, and those pasted into it, to `given`; pasted text is left to the text box.
pub fn hear_given(given: UnboundedSender<Vec<File>>) {
    let heard = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        let data = match event.dyn_ref::<ClipboardEvent>() {
            Some(pasted) => pasted.clipboard_data(),
            None => event.dyn_ref::<DragEvent>().and_then(DragEvent::data_transfer),
        };
        let Some(data) = data else { return };
        let files = listed(data.files());
        if files.is_empty() || data.get_data("text/plain").is_ok_and(|text| !text.is_empty()) {
            return;
        }
        event.prevent_default();
        let given = given.clone();
        spawn_local(async move {
            given.send(read_all(files).await).ok();
        });
    });
    let Some(page) = web_sys::window() else { return };
    for event in ["paste", "drop"] {
        page.add_event_listener_with_callback_and_bool(event, heard.as_ref().unchecked_ref(), true)
            .ok();
    }
    // The page keeps it for as long as it is open.
    heard.into_js_value();
}

/// A page is given no paths: what is dropped on it comes through the browser.
pub fn read(_: Vec<PathBuf>, _: &App) -> Task<Vec<File>> {
    Task::ready(Vec::new())
}

/// The engine's folders are on another computer, so the window lists them itself.
pub fn pick_folder(_: &App) -> Option<Task<Option<String>>> {
    None
}

/// A file about to be downloaded.
pub struct Place(String);

pub fn place(name: &str, _: &App) -> Task<Option<Place>> {
    Task::ready(Some(Place(name.to_string())))
}

impl Place {
    /// Downloads the file, saying under which name.
    pub fn write(self, bytes: &[u8]) -> Result<String, String> {
        self.download(bytes).map_err(|error| format!("{error:?}"))?;
        Ok(self.0)
    }

    fn download(&self, bytes: &[u8]) -> Result<(), JsValue> {
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let blob = Blob::new_with_u8_array_sequence(&parts)?;
        let url = Url::create_object_url_with_blob(&blob)?;
        if let Some(link) = element::<HtmlAnchorElement>("a") {
            link.set_href(&url);
            link.set_download(&self.0);
            link.click();
        }
        Url::revoke_object_url(&url)
    }
}

fn storage() -> Option<Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn key(path: &Path) -> String {
    format!("drift3:{}", path.display())
}

/// What Drift keeps at `path`.
pub fn kept(path: &Path) -> Result<Vec<u8>, String> {
    let kept = storage()
        .and_then(|storage| storage.get_item(&key(path)).ok()?)
        .ok_or("nothing is kept there")?;
    STANDARD.decode(kept).map_err(|error| error.to_string())
}

/// Keeps `bytes` at `path`.
pub fn keep(path: &Path, bytes: &[u8]) -> Result<(), String> {
    storage()
        .ok_or("this page may not keep anything")?
        .set_item(&key(path), &STANDARD.encode(bytes))
        .map_err(|_| "there is no more room for it".to_string())?;
    super::transport::save_storage();
    Ok(())
}

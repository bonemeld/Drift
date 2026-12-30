//! What the page does with whoever holds it: the phone app, which hands it what the phone gave and tells its user of
//! things while it is out of sight, or a browser, whose own notifications it uses.

use std::cell::RefCell;
use std::collections::BTreeMap;

use drift_types::alert::{Kind, WORDS};
use drift_types::remote::{Device, Handed, Look, Watch};
use gpui_kit::{AnyElement, Context, IntoElement as _, StatefulInteractiveElement as _, SystemNotification, Window};
use js_sys::{Array, Object, Reflect};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise, spawn_local};
use web_sys::{Blob, BlobPropertyBag, Notification, NotificationOptions, NotificationPermission};

use super::files::File;
use super::transport::{call, in_app};
use crate::app::Shell;
use crate::engine::Method;
use crate::i18n::{find, t};
use crate::settings::rows;
use crate::shared::Shared;

/// The strings the phone's notifications need besides those of the alerts themselves.
const OWN_WORDS: [&str; 3] = [
    "drift.permissions.decision.allow",
    "drift.permissions.decision.deny",
    "drift.phone.watching",
];
/// The kind of what is pasted.
const PLAIN: &str = "text/plain";
/// Before asking again, when the app did not answer, in milliseconds.
const AGAIN: i32 = 5000;

#[derive(Serialize)]
struct Switch {
    on: bool,
}

thread_local! {
    /// The colours the bars are to have, until the phone has them.
    static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
    /// Where a notification that was clicked says which conversation it was of.
    static OPENS: RefCell<Option<UnboundedSender<Handed>>> = const { RefCell::new(None) };
    /// The browser's notifications by the conversation each is of.
    static SHOWN: RefCell<BTreeMap<String, Notification>> = const { RefCell::new(BTreeMap::new()) };
}

fn post(path: &'static str, body: &impl Serialize) {
    let sent = call::<serde_json::Value>(Method::POST, path, serde_json::to_vec(body).ok());
    spawn_local(async move {
        if let Err(error) = sent.await {
            web_sys::console::warn_1(&format!("drift: {path}: {error}").into());
        }
    });
}

#[derive(Deserialize)]
struct Copied {
    text: Option<String>,
}

/// Reads the clipboard through the phone app, as the web view refuses its page.
fn read_clipboard() -> js_sys::Promise {
    let asked = call::<Copied>(Method::GET, "/clipboard", None);
    future_to_promise(async move {
        let text = asked.await?.text.unwrap_or_default();
        let options = BlobPropertyBag::new();
        options.set_type(PLAIN);
        let blob = Blob::new_with_str_sequence_and_options(&Array::of1(&text.into()), &options)?;
        let item = Object::new();
        let give = Closure::<dyn FnMut() -> js_sys::Promise<Blob>>::new(move || js_sys::Promise::resolve(&blob));
        Reflect::set(&item, &"types".into(), &Array::of1(&PLAIN.into()))?;
        Reflect::set(&item, &"getType".into(), &give.into_js_value())?;
        Ok(Array::of1(&item).into())
    })
}

/// Lets Paste work in the phone app.
fn lend_clipboard() {
    let Some(clipboard) = web_sys::window()
        .and_then(|window| Reflect::get(window.navigator().as_ref(), &"clipboard".into()).ok())
        .filter(JsValue::is_object)
    else {
        return;
    };
    let read = Closure::<dyn FnMut() -> js_sys::Promise>::new(read_clipboard);
    Reflect::set(&clipboard, &"read".into(), &read.into_js_value()).ok();
}

/// Colours the phone's bars around the page, one after another so the last asked for stays.
pub fn dress(background: &str, light: bool) {
    let look = Look {
        background: background.to_string(),
        light,
    };
    if !in_app() || LOOK.with_borrow_mut(|wanted| wanted.replace(look)).is_some() {
        return;
    }
    spawn_local(async {
        while let Some(look) = LOOK.with_borrow(Clone::clone) {
            call::<serde_json::Value>(Method::POST, "/look", serde_json::to_vec(&look).ok())
                .await
                .ok();
            LOOK.with_borrow_mut(|wanted| wanted.take_if(|wanted| *wanted == look));
        }
    });
}

async fn pause(milliseconds: i32) {
    let waited = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds)
                .ok();
        }
    });
    JsFuture::from(waited).await.ok();
}

fn unpacked(handed: Handed) -> Shared {
    use base64::Engine as _;
    let files = handed.files.into_iter().map(|file| File {
        bytes: base64::engine::general_purpose::STANDARD
            .decode(&file.data)
            .map_err(|error| error.to_string()),
        name: file.name,
        path: None,
    });
    Shared {
        text: handed.text,
        files: files.collect(),
    }
}

/// Acts on what comes from outside the page, for as long as it is open.
pub fn follow(shell: &mut Shell, window: &Window, cx: &mut Context<Shell>) {
    let (said, mut heard) = unbounded_channel();
    if in_app() {
        lend_clipboard();
        let said = said.clone();
        spawn_local(async move {
            loop {
                let Ok(handed) = call::<Handed>(Method::GET, "/handed", None).await else {
                    pause(AGAIN).await;
                    continue;
                };
                if said.send(handed).is_err() {
                    return;
                }
            }
        });
        shell.read_device(cx);
    }
    OPENS.set(Some(said));
    cx.spawn_in(window, async move |this, cx| {
        while let Some(handed) = heard.recv().await {
            this.update_in(cx, |shell, window, cx| match handed.session.clone() {
                Some(session) => {
                    shell.uncover(cx);
                    shell.open(Some(session), window, cx);
                }
                None => shell.offer_shared(unpacked(handed), cx),
            })
            .ok();
        }
    })
    .detach();
}

/// Tells the user through the browser; the phone app does it itself.
pub fn notify(_: &super::Host, notification: SystemNotification, _: &Context<Shell>) {
    if in_app() || Notification::permission() != NotificationPermission::Granted {
        return;
    }
    let options = NotificationOptions::new();
    options.set_body(&notification.body);
    options.set_tag(&notification.tag);
    let Ok(shown) = Notification::new_with_options(&notification.title, &options) else {
        return;
    };
    let session = notification.tag.to_string();
    let clicked = Closure::once_into_js(move || {
        if let Some(window) = web_sys::window() {
            window.focus().ok();
        }
        let handed = Handed {
            session: Some(session),
            ..Handed::default()
        };
        OPENS.with_borrow(|opens| opens.as_ref().map(|opens| opens.send(handed).ok()));
    });
    shown.set_onclick(Some(clicked.unchecked_ref()));
    SHOWN.with_borrow_mut(|all| all.insert(notification.tag.to_string(), shown));
}

/// Takes back what the browser still shows of a conversation; the phone app takes back its own.
pub fn unnotify(_: &super::Host, session: &str, _: &Context<Shell>) {
    if let Some(shown) = SHOWN.with_borrow_mut(|all| all.remove(session)) {
        shown.close();
    }
}

/// What the browser or the phone needs before it tells the user anything, over the switches of what it tells.
pub fn notice_rows(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    if in_app() {
        let on = shell.host.device.as_ref().map(|device| device.watches);
        let row = rows::switch(
            "phone-watch",
            (
                t("drift.phone.watch.title").into(),
                t("drift.phone.watch.description").into(),
            ),
            on,
            std::rc::Rc::new(|shell, cx| {
                let on = !shell.host.device.as_ref().is_some_and(|device| device.watches);
                if on && Kind::ALL.into_iter().all(|kind| !shell.prefs.alerts.of(kind).notify) {
                    shell.prefs.update(|prefs| {
                        for kind in Kind::ALL {
                            prefs.alerts.of_mut(kind).notify = true;
                        }
                    });
                }
                shell.watch_out_of_sight(on, cx);
            }),
            cx,
        );
        return vec![row];
    }
    if Notification::permission() != NotificationPermission::Default {
        return Vec::new();
    }
    let ask = rows::button("browser-notices", t("drift.phone.browser.allow")).on_click(cx.listener(|_, _, _, cx| {
        let (done, answered) = tokio::sync::oneshot::channel();
        spawn_local(async move {
            if let Ok(asked) = Notification::request_permission() {
                JsFuture::from(asked).await.ok();
            }
            done.send(()).ok();
        });
        cx.spawn(async move |this, cx| {
            answered.await.ok();
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }));
    let row = rows::row(
        "browser-notices-row",
        t("drift.phone.browser.title"),
        t("drift.phone.browser.description"),
    );
    vec![gpui_kit::ParentElement::child(row, ask).into_any_element()]
}

/// Asks for a finger, a face or a PIN; none where the phone has none of them set up.
pub fn lock_row(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let on = shell.host.device.as_ref()?.locks?;
    let change = move |shell: &mut Shell, cx: &mut Context<Shell>| {
        post("/lock", &Switch { on: !on });
        if let Some(device) = &mut shell.host.device {
            device.locks = Some(!on);
        }
        cx.notify();
    };
    let copy = (
        t("drift.phone.lock.title").into(),
        t("drift.phone.lock.description").into(),
    );
    Some(rows::switch("phone-lock", copy, Some(on), std::rc::Rc::new(change), cx))
}

impl Shell {
    /// Shows the conversations to choose from for what another app shared.
    fn offer_shared(&mut self, shared: Shared, cx: &mut Context<Self>) {
        self.close_modal(cx);
        self.shared = Some(shared);
        self.drawer.show(true);
        cx.notify();
    }

    fn read_device(&mut self, cx: &mut Context<Self>) {
        self.keep_device(call(Method::GET, "/device", None), cx);
    }

    fn keep_device(&mut self, answer: crate::engine::Pending<Result<Device, String>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |shell, cx| match answer {
                Ok(device) => {
                    shell.host.device = Some(device);
                    cx.notify();
                }
                Err(error) => shell.fail_with(error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Has the phone tell its user of what the switches allow while the app is out of sight, or stops it.
    fn watch_out_of_sight(&mut self, on: bool, cx: &mut Context<Self>) {
        let kinds = Kind::ALL.into_iter().filter(|kind| self.prefs.alerts.of(*kind).notify);
        let words = WORDS.into_iter().chain(OWN_WORDS);
        let watch = Watch {
            on,
            kinds: kinds.collect(),
            words: words
                .filter_map(|key| Some((key.to_string(), find(key)?.to_string())))
                .collect(),
        };
        self.keep_device(call(Method::POST, "/watch", serde_json::to_vec(&watch).ok()), cx);
    }

    /// What the user wants to hear of changed, or the language it is said in.
    pub fn alerts_changed(&mut self, cx: &mut Context<Self>) {
        if self.host.device.as_ref().is_some_and(|device| device.watches) {
            self.watch_out_of_sight(true, cx);
        }
    }
}

//! Sound through the browser: it plays files, and speaks with the device's voices where it has any.

use std::future::Future;
use std::pin::pin;

use futures_util::future::{Either, select};
use tokio::sync::{mpsc, oneshot};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Blob, BlobPropertyBag, EventTarget, HtmlAudioElement, SpeechSynthesis, SpeechSynthesisUtterance,
    SpeechSynthesisVoice, Url,
};

use crate::i18n::t;
use crate::sound::Speaker;

/// How long the browser may take to name its voices, in milliseconds.
const NAMED: i32 = 1500;

type Ended = Result<(), String>;

/// Does `work` in the page, dropping it when what is handed back is.
fn run<T: Send + 'static>(work: impl Future<Output = T> + 'static) -> impl Future<Output = Option<T>> + Send {
    let (mut done, ended) = oneshot::channel();
    spawn_local(async move {
        let ended = match select(Box::pin(work), pin!(done.closed())).await {
            Either::Left((ended, _)) => Some(ended),
            Either::Right(_) => None,
        };
        if let Some(ended) = ended {
            done.send(ended).ok();
        }
    });
    async move { ended.await.ok() }
}

/// Listens for events of one thing until dropped.
struct Ear {
    target: EventTarget,
    events: &'static [&'static str],
    listener: Closure<dyn FnMut(JsValue)>,
}

impl Ear {
    /// Hears `events` of `target`, each by its place among them.
    fn new(target: &EventTarget, events: &'static [&'static str]) -> (Self, mpsc::UnboundedReceiver<usize>) {
        let (said, heard) = mpsc::unbounded_channel();
        let listener = Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
            let kind = event.unchecked_into::<web_sys::Event>().type_();
            if let Some(at) = events.iter().position(|event| *event == kind) {
                said.send(at).ok();
            }
        });
        for event in events {
            target
                .add_event_listener_with_callback(event, listener.as_ref().unchecked_ref())
                .ok();
        }
        let ear = Self {
            target: target.clone(),
            events,
            listener,
        };
        (ear, heard)
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        for event in self.events {
            self.target
                .remove_event_listener_with_callback(event, self.listener.as_ref().unchecked_ref())
                .ok();
        }
    }
}

/// Silent once dropped.
struct Playing {
    audio: HtmlAudioElement,
    url: String,
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.audio.pause().ok();
        Url::revoke_object_url(&self.url).ok();
    }
}

fn playing(bytes: &[u8], mime: &str) -> Result<Playing, JsValue> {
    let kind = BlobPropertyBag::new();
    kind.set_type(mime);
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let url = Url::create_object_url_with_blob(&Blob::new_with_u8_array_sequence_and_options(&parts, &kind)?)?;
    let audio = HtmlAudioElement::new_with_src(&url)?;
    Ok(Playing { audio, url })
}

/// Plays a sound to its end; dropped sooner, it stops.
pub async fn play(bytes: Vec<u8>, mime: &str) -> Ended {
    let mime = mime.to_string();
    let played = run(async move {
        let failed = |_| t("drift.voice.read.playback").to_string();
        let playing = playing(&bytes, &mime).map_err(failed)?;
        let (_ear, mut heard) = Ear::new(&playing.audio, &["ended", "error"]);
        JsFuture::from(playing.audio.play().map_err(failed)?)
            .await
            .map_err(failed)?;
        match heard.recv().await {
            Some(1) => Err(failed(JsValue::NULL)),
            _ => Ok(()),
        }
    });
    played.await.unwrap_or(Ok(()))
}

/// What speaks in this browser; a phone app's page has nothing that does.
fn synthesis() -> Option<SpeechSynthesis> {
    let window = web_sys::window()?;
    js_sys::Reflect::has(&window, &"speechSynthesis".into())
        .is_ok_and(|has| has)
        .then(|| window.speech_synthesis().ok())?
}

/// The voices that speak on the device; the others would send the text away.
fn local(synthesis: &SpeechSynthesis) -> Vec<SpeechSynthesisVoice> {
    let voices = synthesis.get_voices().into_iter();
    voices
        .map(wasm_bindgen::JsCast::unchecked_into::<SpeechSynthesisVoice>)
        .filter(SpeechSynthesisVoice::local_service)
        .collect()
}

/// The device's voices, which the browser may name only a moment after it is asked.
async fn voices(synthesis: &SpeechSynthesis) -> Vec<SpeechSynthesisVoice> {
    let known = local(synthesis);
    if !known.is_empty() {
        return known;
    }
    let (_ear, mut heard) = Ear::new(synthesis, &["voiceschanged"]);
    let waited = JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, NAMED)
                .ok();
        }
    }));
    select(pin!(heard.recv()), waited).await;
    local(synthesis)
}

pub async fn speakers() -> Vec<Speaker> {
    let found = run(async {
        let synthesis = synthesis()?;
        let voices = voices(&synthesis).await.into_iter();
        let speakers = voices.map(|voice| Speaker {
            id: voice.voice_uri(),
            name: voice.name(),
            language: voice.lang(),
        });
        Some(speakers.collect())
    });
    found.await.flatten().unwrap_or_default()
}

/// Quiet once dropped.
struct Speaking(SpeechSynthesis);

impl Drop for Speaking {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Speaks `text` in the voice asked for, or the browser's own choice when it is gone; dropped sooner, it stops.
pub async fn say(text: &str, voice: Option<&str>) -> Ended {
    let (text, voice) = (text.to_string(), voice.map(str::to_string));
    let spoken = run(async move {
        let none = || t("drift.voice.read.noLocalVoice").to_string();
        let failed = || t("drift.voice.read.playback").to_string();
        let synthesis = synthesis().ok_or_else(none)?;
        let voices = voices(&synthesis).await;
        let chosen = voices.iter().find(|known| voice == Some(known.voice_uri()));
        let chosen = chosen.or(voices.first()).ok_or_else(none)?;
        let words = SpeechSynthesisUtterance::new_with_text(&text).map_err(|_| failed())?;
        words.set_voice(Some(chosen));
        let (_ear, mut heard) = Ear::new(&words, &["end", "error"]);
        let speaking = Speaking(synthesis);
        speaking.0.speak(&words);
        match heard.recv().await {
            Some(1) => Err(failed()),
            _ => Ok(()),
        }
    });
    spoken.await.unwrap_or(Ok(()))
}

//! The microphone through the browser, which asks its user the first time.

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AudioContext, AudioContextOptions, AudioWorkletNode, Blob, BlobPropertyBag, DomException, MediaDeviceInfo,
    MediaDeviceKind, MediaDevices, MediaStream, MediaStreamConstraints, MediaStreamTrack, MessageEvent, Url,
};

use crate::voice::capture::{Device, Heard, Trouble};
use crate::voice::phrases::{BLOCK, RATE};

const LISTENER: &str = "drift-capture";
/// Runs on the browser's own sound thread, which only takes a script of its own.
const SCRIPT: &str = "registerProcessor('drift-capture', class extends AudioWorkletProcessor {
    process(inputs) {
        const heard = inputs[0]?.[0];
        if (heard?.length) this.port.postMessage(heard.slice());
        return true;
    }
});";

/// An open microphone, closed when dropped.
pub struct Mic {
    _open: oneshot::Sender<()>,
}

/// What is listening; the browser shows the microphone in use until it is dropped.
struct Open {
    stream: MediaStream,
    context: AudioContext,
    node: Option<AudioWorkletNode>,
    _heard: Closure<dyn FnMut(MessageEvent)>,
    _lost: Closure<dyn FnMut()>,
}

impl Drop for Open {
    fn drop(&mut self) {
        if let Some(port) = self.node.as_ref().and_then(|node| node.port().ok()) {
            port.set_onmessage(None);
        }
        for track in tracks(&self.stream) {
            track.set_onended(None);
            track.stop();
        }
        self.context.close().ok();
    }
}

fn tracks(stream: &MediaStream) -> impl Iterator<Item = MediaStreamTrack> {
    stream
        .get_audio_tracks()
        .into_iter()
        .map(wasm_bindgen::JsCast::unchecked_into)
}

impl From<JsValue> for Trouble {
    fn from(error: JsValue) -> Self {
        match error.dyn_ref::<DomException>().map(DomException::name).as_deref() {
            Some("NotAllowedError" | "SecurityError") => Self::Denied,
            Some("NotFoundError" | "OverconstrainedError") => Self::Missing,
            _ => Self::Failed,
        }
    }
}

fn media() -> Result<MediaDevices, Trouble> {
    let navigator = web_sys::window().ok_or(Trouble::Missing)?.navigator();
    // A page that did not come over a safe connection has none.
    let media = navigator.media_devices().map_err(|_| Trouble::Missing)?;
    match media.is_undefined() {
        true => Err(Trouble::Missing),
        false => Ok(media),
    }
}

async fn stream(device: Option<&str>) -> Result<MediaStream, Trouble> {
    let wanted = js_sys::Object::new();
    let set = |key: &str, value: &JsValue| js_sys::Reflect::set(&wanted, &key.into(), value);
    for effect in ["echoCancellation", "noiseSuppression", "autoGainControl"] {
        set(effect, &true.into())?;
    }
    if let Some(device) = device {
        let exact = js_sys::Object::new();
        js_sys::Reflect::set(&exact, &"exact".into(), &device.into())?;
        set("deviceId", &exact)?;
    }
    let constraints = MediaStreamConstraints::new();
    constraints.set_audio(&wanted);
    let asked = media()?.get_user_media_with_constraints(&constraints)?;
    Ok(JsFuture::from(asked).await?.unchecked_into())
}

/// A context at the rate speech is recognized at, so the browser does the resampling.
fn context() -> Result<AudioContext, JsValue> {
    let options = AudioContextOptions::new();
    options.set_sample_rate(RATE as f32);
    AudioContext::new_with_context_options(&options)
}

async fn add_script(context: &AudioContext) -> Result<(), JsValue> {
    let kind = BlobPropertyBag::new();
    kind.set_type("text/javascript");
    let script = Blob::new_with_str_sequence_and_options(&js_sys::Array::of1(&SCRIPT.into()), &kind)?;
    let url = Url::create_object_url_with_blob(&script)?;
    let added = JsFuture::from(context.audio_worklet()?.add_module(&url)?).await;
    Url::revoke_object_url(&url)?;
    added.map(|_| ())
}

/// Hands on what comes in, in blocks of the one size.
fn blocks(said: UnboundedSender<Heard>) -> Closure<dyn FnMut(MessageEvent)> {
    let mut held: Vec<i16> = Vec::new();
    Closure::new(move |event: MessageEvent| {
        let samples = js_sys::Float32Array::new(&event.data()).to_vec().into_iter();
        held.extend(samples.map(|sample| (sample.clamp(-1., 1.) * f32::from(i16::MAX)) as i16));
        while held.len() >= BLOCK {
            let rest = held.split_off(BLOCK);
            said.send(Heard::Block(std::mem::replace(&mut held, rest))).ok();
        }
    })
}

async fn open(device: Option<&str>, said: &UnboundedSender<Heard>) -> Result<Open, Trouble> {
    let stream = match (stream(device).await, device) {
        (Err(Trouble::Missing), Some(_)) => stream(None).await?,
        (stream, _) => stream?,
    };
    let lost = said.clone();
    let mut open = Open {
        context: context().inspect_err(|_| tracks(&stream).for_each(|track| track.stop()))?,
        stream,
        node: None,
        _heard: blocks(said.clone()),
        _lost: Closure::new(move || {
            lost.send(Heard::Lost(Trouble::Failed)).ok();
        }),
    };
    for track in tracks(&open.stream) {
        track.set_onended(Some(open._lost.as_ref().unchecked_ref()));
    }
    add_script(&open.context).await?;
    let node = AudioWorkletNode::new(&open.context, LISTENER)?;
    node.port()?.set_onmessage(Some(open._heard.as_ref().unchecked_ref()));
    let source = open.context.create_media_stream_source(&open.stream)?;
    source.connect_with_audio_node(&node)?;
    // Only what reaches the speakers is run; the listener itself says nothing.
    node.connect_with_audio_node(&open.context.destination())?;
    open.node = Some(node);
    JsFuture::from(open.context.resume()?).await?;
    Ok(open)
}

/// Opens `device`, or the browser's own choice when it is not there, and hands on what it hears.
pub fn listen(device: Option<String>) -> (Mic, UnboundedReceiver<Heard>) {
    let (said, heard) = unbounded_channel();
    let (keep, closed) = oneshot::channel::<()>();
    spawn_local(async move {
        match open(device.as_deref(), &said).await {
            Ok(_open) => {
                said.send(Heard::Started).ok();
                closed.await.ok();
            }
            Err(trouble) => {
                said.send(Heard::Lost(trouble)).ok();
            }
        }
    });
    (Mic { _open: keep }, heard)
}

/// The microphones, which the browser names only once one has been allowed.
pub async fn devices() -> Vec<Device> {
    let (done, found) = oneshot::channel();
    spawn_local(async move {
        done.send(list().await.unwrap_or_default()).ok();
    });
    found.await.unwrap_or_default()
}

async fn list() -> Result<Vec<Device>, Trouble> {
    let found = JsFuture::from(media()?.enumerate_devices()?).await?;
    let found = js_sys::Array::from(&found).into_iter();
    Ok(found
        .map(wasm_bindgen::JsCast::unchecked_into::<MediaDeviceInfo>)
        .filter(|device| device.kind() == MediaDeviceKind::Audioinput && !device.label().is_empty())
        .map(|device| Device {
            id: device.device_id(),
            name: device.label(),
        })
        .collect())
}

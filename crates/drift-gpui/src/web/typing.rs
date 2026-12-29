//! What a phone's keyboard types. It composes each word, and goes back to one it wrote to correct it, saying only what the
//! word is now; GPUI adds that beside what stood there. So GPUI hears of no composing here, only that its field changed,
//! and works out from the field what was replaced.

use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;
use web_sys::{Event, InputEvent, InputEventInit};

pub fn follow() {
    for step in ["compositionstart", "compositionupdate", "compositionend"] {
        listen(step, |event| event.stop_immediate_propagation());
    }
    listen("input", |event| {
        if event.dyn_ref::<InputEvent>().is_some_and(InputEvent::is_composing) {
            event.stop_immediate_propagation();
            changed(event);
        }
    });
}

/// Tells GPUI its field changed, as `event` did, but not that a word is being composed.
fn changed(event: &Event) {
    let init = InputEventInit::new();
    init.set_bubbles(true);
    if let (Ok(plain), Some(field)) = (InputEvent::new_with_event_init_dict("input", &init), event.target()) {
        field.dispatch_event(&plain).ok();
    }
}

/// Hears `event` before GPUI does, on a screen for fingers.
fn listen(event: &str, hear: impl Fn(&Event) + 'static) {
    let heard = Closure::<dyn Fn(Event)>::new(move |event: Event| {
        if crate::design::touch() {
            hear(&event);
        }
    });
    if let Some(page) = web_sys::window() {
        page.add_event_listener_with_callback_and_bool(event, heard.into_js_value().unchecked_ref(), true)
            .ok();
    }
}

//! Fingers on the page. GPUI settles a finger's way by its first few points and throws a list at the quickest it went, so
//! it is only told of a finger once `finger` knows its way, and what one throws is scrolled from here.

use std::cell::{Cell, RefCell};

use gpui_kit::{
    App, Context, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, WeakEntity, Window, point, px,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;
use web_sys::{PointerEvent, PointerEventInit};
use web_time::Instant;

use crate::app::Shell;
use crate::finger::{Coast, Track, Way, moved, turned, way};
use crate::wheel;

/// Points a second under which a tap on what still coasts means what it is on.
const CREEPING: f32 = 100.;

#[derive(Clone, Copy, PartialEq)]
enum Goes {
    Unsettled,
    /// GPUI scrolls by it.
    On(Way),
    /// Something else has it: a sheet's grip, a selection.
    Elsewhere,
}

struct Finger {
    id: i32,
    from: (f32, f32),
    /// How far up or down it ever was from there.
    furthest: f32,
    track: Track,
    goes: Goes,
    /// It came down on something still moving, which only stops.
    caught: bool,
}

struct Thrown {
    position: Point<Pixels>,
    way: Way,
    coast: Coast,
    since: Instant,
    sent: f32,
    /// Points a second lately, and none once it no longer moves anything.
    speed: f32,
}

/// Who a pan GPUI told of belongs to.
#[derive(Clone, Copy, PartialEq)]
enum Pan {
    Nobody,
    Page,
    Drawer,
}

thread_local! {
    static FINGER: RefCell<Option<Finger>> = const { RefCell::new(None) };
    static THROWN: RefCell<Option<Thrown>> = const { RefCell::new(None) };
    static STEPPING: Cell<bool> = const { Cell::new(false) };
    static PAN: Cell<Pan> = const { Cell::new(Pan::Nobody) };
    static DRAWER: Cell<f32> = const { Cell::new(0.) };
}

/// The drawer hears of a pan before anything else does, and says when it follows one.
pub fn panned(by_drawer: bool) {
    PAN.set(if by_drawer { Pan::Drawer } else { Pan::Page });
}

/// The sign of the sideways way that moves the drawer now, or zero.
pub fn drawer_moves(sign: f32) {
    DRAWER.set(sign);
}

/// Takes away the browser's guess at where a finger goes next, which GPUI would scroll to: Android's WebView makes it in
/// the screen's pixels rather than the page's, so the chat jumped by half the finger's height.
fn no_guesses() {
    if let Some(page) = web_sys::window() {
        let events = js_sys::Reflect::get(&page, &"PointerEvent".into())
            .and_then(|kind| js_sys::Reflect::get(&kind, &"prototype".into()));
        if let Ok(events) = events {
            let events: &js_sys::Object = events.unchecked_ref();
            js_sys::Reflect::delete_property(events, &"getPredictedEvents".into()).ok();
        }
    }
}

pub fn follow(window: &Window, cx: &Context<Shell>) {
    no_guesses();
    let (threw, mut heard) = unbounded_channel();
    listen("pointerdown", down);
    listen("pointermove", drawn);
    listen("pointerup", move |event| lifted(event, &threw));
    listen("pointercancel", |event| {
        FINGER.with_borrow_mut(|finger| finger.take_if(|finger| finger.id == event.pointer_id()));
    });
    cx.spawn_in(window, async move |this, cx| {
        while heard.recv().await.is_some() {
            let shell = this.clone();
            this.update_in(cx, |_, window, _| {
                if !STEPPING.replace(true) {
                    step(shell, window);
                }
            })
            .ok();
        }
    })
    .detach();
}

/// Hears a finger's `event` before GPUI does; what this module sends GPUI is not a finger's.
fn listen(event: &str, hear: impl Fn(&PointerEvent) + 'static) {
    let heard = Closure::<dyn Fn(PointerEvent)>::new(move |event: PointerEvent| {
        if event.is_trusted() && event.pointer_type() == "touch" {
            hear(&event);
        }
    });
    if let Some(page) = web_sys::window() {
        page.add_event_listener_with_callback_and_bool(event, heard.into_js_value().unchecked_ref(), true)
            .ok();
    }
}

fn place(event: &PointerEvent) -> (f32, f32) {
    let part = |name: &str| {
        let part = js_sys::Reflect::get(event, &name.into()).ok();
        part.and_then(|part| part.as_f64()).unwrap_or_default() as f32
    };
    (part("clientX"), part("clientY"))
}

fn down(event: &PointerEvent) {
    let caught = THROWN.take().is_some_and(|thrown| thrown.speed > CREEPING);
    if !event.is_primary() {
        return;
    }
    let from = place(event);
    let mut track = Track::default();
    track.add(event.time_stamp(), from.0, from.1);
    FINGER.set(Some(Finger {
        id: event.pointer_id(),
        from,
        furthest: 0.,
        track,
        goes: Goes::Unsettled,
        caught,
    }));
}

fn drawn(event: &PointerEvent) {
    let Some(mut finger) = FINGER.with_borrow_mut(|finger| finger.take_if(|finger| finger.id == event.pointer_id()))
    else {
        return;
    };
    let places = event.get_coalesced_events();
    for each in places.iter().map(|each| each.unchecked_into::<PointerEvent>()) {
        let (x, y) = place(&each);
        finger.track.add(each.time_stamp(), x, y);
    }
    let (x, y) = place(event);
    if places.length() == 0 {
        finger.track.add(event.time_stamp(), x, y);
    }
    let (across, along) = (x - finger.from.0, y - finger.from.1);
    finger.furthest = finger.furthest.max(along.abs());
    match finger.goes {
        Goes::Unsettled => {
            event.stop_immediate_propagation();
            if let Some(way) = way(across, along, DRAWER.get()) {
                finger.goes = settle(event, &finger, way, (x, y));
            }
        }
        Goes::On(Way::UpDown) if turned(across, finger.furthest, DRAWER.get()) => {
            event.stop_immediate_propagation();
            send("pointercancel", event, (x, y));
            send("pointerdown", event, finger.from);
            finger.goes = settle(event, &finger, Way::Sideways, (x, y));
        }
        Goes::On(_) | Goes::Elsewhere => {}
    }
    FINGER.set(Some(finger));
}

/// Tells GPUI of a finger whose way is known, straight that way, as it takes the way from this one move.
fn settle(event: &PointerEvent, finger: &Finger, way: Way, (x, y): (f32, f32)) -> Goes {
    PAN.set(Pan::Nobody);
    match way {
        Way::Sideways => send("pointermove", event, (x, finger.from.1)),
        Way::UpDown => send("pointermove", event, (finger.from.0, y)),
    }
    match PAN.get() {
        Pan::Nobody => Goes::Elsewhere,
        Pan::Page | Pan::Drawer => Goes::On(way),
    }
}

fn lifted(event: &PointerEvent, threw: &UnboundedSender<()>) {
    let Some(finger) = FINGER.with_borrow_mut(|finger| finger.take_if(|finger| finger.id == event.pointer_id())) else {
        return;
    };
    let at = place(event);
    let far = moved(at.0 - finger.from.0, at.1 - finger.from.1);
    let way = match finger.goes {
        Goes::Elsewhere => return,
        Goes::Unsettled if !far && !finger.caught => return,
        Goes::Unsettled => None,
        Goes::On(way) => Some(way),
    };
    // Lifted, a finger that did not press ends for GPUI as one taken away, which throws and presses nothing.
    event.stop_immediate_propagation();
    send("pointercancel", event, at);
    let Some(way) = way.filter(|_| PAN.get() == Pan::Page) else {
        return;
    };
    let speed = finger.track.thrown(way, event.time_stamp());
    if speed == 0. {
        return;
    }
    wheel::begin();
    THROWN.set(Some(Thrown {
        position: point(px(finger.from.0), px(finger.from.1)),
        way,
        coast: Coast::new(speed),
        since: Instant::now(),
        sent: 0.,
        speed: speed.abs(),
    }));
    threw.send(()).ok();
}

fn send(kind: &str, event: &PointerEvent, (x, y): (f32, f32)) {
    let init = PointerEventInit::new();
    init.set_pointer_id(event.pointer_id());
    init.set_pointer_type("touch");
    init.set_client_x(x.round() as i32);
    init.set_client_y(y.round() as i32);
    let copy = PointerEvent::new_with_event_init_dict(kind, &init);
    if let (Ok(copy), Some(target)) = (copy, event.target()) {
        target.dispatch_event(&copy).ok();
    }
}

impl Thrown {
    /// How far to scroll by now, and whether that was the last of it.
    fn step(&mut self) -> (Point<Pixels>, bool) {
        let gone = self.since.elapsed().as_secs_f32();
        let place = self.coast.place(gone);
        let by = place - self.sent;
        self.sent = place;
        self.speed = (self.coast.place(gone + 0.01) - place).abs() * 100.;
        let by = match self.way {
            Way::Sideways => point(px(by), px(0.)),
            Way::UpDown => point(px(0.), px(by)),
        };
        (by, self.coast.over(gone))
    }
}

/// Scrolls what was thrown, frame by frame, until it stops, meets an end or a finger comes down.
fn step(shell: WeakEntity<Shell>, window: &Window) {
    window.on_next_frame(move |window, cx| {
        let stepped = THROWN.with_borrow_mut(|thrown| thrown.as_mut().map(|thrown| (thrown.position, thrown.step())));
        let Some((position, (by, last))) = stepped else {
            return STEPPING.set(false);
        };
        let chat = |cx: &App| shell.upgrade().map(|shell| shell.read(cx).transcript.read(cx).top(cx));
        let before = chat(cx);
        let event = ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(by),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Touch,
            ..Default::default()
        };
        let on_page = wheel::send(event, window, cx);
        let on_chat = shell
            .upgrade()
            .is_some_and(|shell| shell.read(cx).chat_at(position, cx));
        let ended = on_page && on_chat && by.y.abs() >= px(1.) && before == chat(cx);
        if last || ended {
            THROWN.set(None);
            return STEPPING.set(false);
        }
        step(shell, window);
    });
}

//! Fingers on the page. GPUI settles a finger's way by its first few points and throws a list at the quickest it went, so
//! it is only told of a finger once `finger` knows its way, and what one throws is scrolled from here.

use std::cell::{Cell, RefCell};

use gpui_kit::{
    App, Bounds, Context, PinchEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase,
    WeakEntity, Window, point, px,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;
use web_sys::{PointerEvent, PointerEventInit};
use web_time::Instant;

use crate::app::Shell;
use crate::finger::{Coast, Pair, Track, Way, moved, pinched, turned, way};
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
    /// It moves the picture being looked at, alone or with a second finger.
    Picture,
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
    at: (f32, f32),
}

struct Thrown {
    position: Point<Pixels>,
    way: Way,
    coast: Coast,
    since: Instant,
    sent: f32,
    speed: f32,
    /// Where what it moves is, once it did.
    moving: Option<Bounds<Pixels>>,
}

/// What a finger did that GPUI's window is still to hear of.
enum Did {
    Threw,
    Pinch(PinchEvent),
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
    static SECOND: RefCell<Option<(i32, (f32, f32))>> = const { RefCell::new(None) };
    static PICTURE: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
}

/// The drawer hears of a pan before anything else does, and says when it follows one.
pub fn panned(by_drawer: bool) {
    PAN.set(if by_drawer { Pan::Drawer } else { Pan::Page });
}

/// The sign of the sideways way that moves the drawer now, or zero.
pub fn drawer_moves(sign: f32) {
    DRAWER.set(sign);
}

/// Where a picture is being looked at, which fingers move and zoom.
pub fn looks_at(picture: Option<Bounds<Pixels>>) {
    PICTURE.set(picture);
}

pub fn follow(window: &Window, cx: &Context<Shell>) {
    let (did, mut heard) = unbounded_channel();
    let (pressed, went) = (did.clone(), did.clone());
    listen("pointerdown", move |event| down(event, &pressed));
    listen("pointermove", move |event| drawn(event, &went));
    listen("pointerup", move |event| lifted(event, &did));
    listen("pointercancel", |event| {
        SECOND.take();
        FINGER.with_borrow_mut(|finger| finger.take_if(|finger| finger.id == event.pointer_id()));
    });
    cx.spawn_in(window, async move |this, cx| {
        while let Some(did) = heard.recv().await {
            let shell = this.clone();
            cx.update(|window, cx| match did {
                Did::Threw if !STEPPING.replace(true) => step(shell, window),
                Did::Threw => {}
                Did::Pinch(pinch) => {
                    window.dispatch_event(PlatformInput::Pinch(pinch), cx);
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

fn down(event: &PointerEvent, did: &UnboundedSender<Did>) {
    let from = place(event);
    let on = |area: Option<Bounds<Pixels>>| area.is_some_and(|area| area.contains(&point(px(from.0), px(from.1))));
    let caught = THROWN
        .take()
        .is_some_and(|thrown| thrown.speed > CREEPING && on(thrown.moving));
    if !event.is_primary() {
        return second(event, from, did);
    }
    SECOND.take();
    let mut track = Track::default();
    track.add(event.time_stamp(), from.0, from.1);
    FINGER.set(Some(Finger {
        id: event.pointer_id(),
        from,
        furthest: 0.,
        track,
        goes: Goes::Unsettled,
        caught,
        at: from,
    }));
}

/// A second finger, which only a picture knows what to do with.
fn second(event: &PointerEvent, at: (f32, f32), did: &UnboundedSender<Did>) {
    FINGER.with_borrow_mut(|finger| {
        let Some(finger) = finger.as_mut().filter(|finger| on_picture(finger)) else {
            return;
        };
        event.stop_immediate_propagation();
        if SECOND.with_borrow(Option::is_some) {
            return;
        }
        take_picture(event, finger);
        SECOND.set(Some((event.pointer_id(), at)));
        tell(did, (finger.at, at), 0., TouchPhase::Started);
    });
}

/// Lets a finger move the picture, and GPUI think it gone.
fn take_picture(event: &PointerEvent, finger: &mut Finger) {
    if finger.goes != Goes::Picture {
        finger.goes = Goes::Picture;
        send_as(finger.id, "pointercancel", event, finger.at);
    }
}

fn on_picture(finger: &Finger) -> bool {
    let from = point(px(finger.from.0), px(finger.from.1));
    PICTURE.get().is_some_and(|picture| picture.contains(&from))
}

/// Tells the picture where its fingers are now that one of them is at another place.
fn pinch(finger: &mut Finger, event: &PointerEvent, did: &UnboundedSender<Did>) {
    let now = place(event);
    let then = SECOND.with_borrow_mut(|second| {
        let then = (finger.at, second.map_or(finger.at, |(_, at)| at));
        match second {
            Some((id, at)) if *id == event.pointer_id() => *at = now,
            _ => finger.at = now,
        }
        then
    });
    let since = (
        finger.at,
        SECOND.with_borrow(|second| second.map_or(finger.at, |(_, at)| at)),
    );
    let (_, by) = pinched(then, since);
    tell(did, since, by - 1., TouchPhase::Moved);
}

fn tell(did: &UnboundedSender<Did>, fingers: Pair, delta: f32, phase: TouchPhase) {
    let (middle, _) = pinched(fingers, fingers);
    let pinch = PinchEvent {
        position: point(px(middle.0), px(middle.1)),
        delta,
        phase,
        ..Default::default()
    };
    did.send(Did::Pinch(pinch)).ok();
}

fn drawn(event: &PointerEvent, did: &UnboundedSender<Did>) {
    let on_two = SECOND.with_borrow(|second| second.is_some_and(|(id, _)| id == event.pointer_id()));
    if on_two {
        event.stop_immediate_propagation();
        return FINGER.with_borrow_mut(|finger| {
            if let Some(finger) = finger {
                pinch(finger, event, did);
            }
        });
    }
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
        Goes::Picture => {
            event.stop_immediate_propagation();
            pinch(&mut finger, event, did);
        }
        Goes::Unsettled if on_picture(&finger) => {
            event.stop_immediate_propagation();
            finger.at = (x, y);
            if moved(across, along) {
                take_picture(event, &mut finger);
                tell(did, (finger.at, finger.at), 0., TouchPhase::Started);
            }
        }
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

fn lifted(event: &PointerEvent, did: &UnboundedSender<Did>) {
    if let Some((_, at)) = SECOND.with_borrow_mut(|second| second.take_if(|(id, _)| *id == event.pointer_id())) {
        event.stop_immediate_propagation();
        return FINGER.with_borrow(|finger| {
            let left = finger.as_ref().map_or(at, |finger| finger.at);
            tell(did, (left, left), 0., TouchPhase::Started);
        });
    }
    let Some(finger) = FINGER.with_borrow_mut(|finger| finger.take_if(|finger| finger.id == event.pointer_id())) else {
        return;
    };
    let at = place(event);
    let far = moved(at.0 - finger.from.0, at.1 - finger.from.1);
    let way = match finger.goes {
        Goes::Elsewhere => return,
        Goes::Picture => return stay(event, finger, did),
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
        moving: None,
    }));
    did.send(Did::Threw).ok();
}

/// The first of two fingers on the picture lifted: the other goes on alone.
fn stay(event: &PointerEvent, finger: Finger, did: &UnboundedSender<Did>) {
    event.stop_immediate_propagation();
    if let Some((id, at)) = SECOND.take() {
        tell(did, (at, at), 0., TouchPhase::Started);
        FINGER.set(Some(Finger { id, at, ..finger }));
    }
}

fn send(kind: &str, event: &PointerEvent, at: (f32, f32)) {
    send_as(event.pointer_id(), kind, event, at);
}

/// Tells GPUI of finger `id`, where `event` was heard.
fn send_as(id: i32, kind: &str, event: &PointerEvent, (x, y): (f32, f32)) {
    let init = PointerEventInit::new();
    init.set_pointer_id(id);
    init.set_pointer_type("touch");
    init.set_client_x(x.round() as i32);
    init.set_client_y(y.round() as i32);
    let copy = PointerEvent::new_with_event_init_dict(kind, &init);
    if let (Ok(copy), Some(target)) = (copy, event.target()) {
        // GPUI reads the place from these, which Android's WebView divides by the screen's density in an event a page made.
        for (name, at) in [("offsetX", x), ("offsetY", y)] {
            let value = js_sys::Object::new();
            js_sys::Reflect::set(&value, &"value".into(), &at.round().into()).ok();
            js_sys::Reflect::define_property(&copy, &name.into(), &value).ok();
        }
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
        let list = |cx: &App| shell.upgrade().and_then(|shell| shell.read(cx).list_at(position, cx));
        let before = list(cx);
        let event = ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(by),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Touch,
            ..Default::default()
        };
        let on_page = wheel::send(event, window, cx);
        let after = list(cx);
        let still = before.is_some() && before == after;
        if !still {
            let moving = after.map(|list| list.area);
            THROWN.with_borrow_mut(|thrown| {
                if let Some(thrown) = thrown {
                    thrown.moving = moving;
                }
            });
        }
        let ended = on_page && still && by.y.abs() >= px(1.);
        if last || ended {
            THROWN.set(None);
            return STEPPING.set(false);
        }
        step(shell, window);
    });
}

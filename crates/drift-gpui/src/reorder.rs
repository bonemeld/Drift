//! Dragging a workspace to another place in the sidebar: its block follows the pointer up and down the list while the
//! others slide out of its way, and settles where it is let go.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{
    AnyElement, Bounds, Context, Div, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, ScrollHandle, SharedString, Stateful, Styled as _,
    WeakEntity, canvas, div,
};

use crate::app::Shell;
use crate::design::{color, corner_px, motion, px, touch};

/// Between one workspace's block and the next.
pub const GAP: f32 = 12.;
/// How far the pointer goes before a press is a drag.
const SLACK: f32 = 5.;

/// A block's top and height when the drag began.
#[derive(Clone, Copy)]
struct Place {
    top: Pixels,
    height: Pixels,
}

struct Held {
    id: String,
    pressed: Pixels,
    pointer: Pixels,
    /// How far the list was scrolled when the drag began.
    scrolled: Pixels,
    /// Where it was taken from, once it is dragged, among every block's place.
    from: Option<(usize, Vec<Place>)>,
}

/// The block let go of last, and how far that was from the place it settles in.
struct Landed {
    id: String,
    off: Pixels,
}

#[derive(Default)]
pub struct Reorder {
    boxes: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    held: Option<Held>,
    landed: Option<Landed>,
    /// Counts the drags, so what slides in one starts afresh in the next.
    drags: usize,
    /// The press now ending dragged something, so it is no click.
    moved: bool,
}

impl Held {
    /// How far the block is from where it was taken, within the list.
    fn off(&self, scrolled: Pixels) -> Pixels {
        let Some((from, places)) = &self.from else {
            return Pixels::ZERO;
        };
        let (own, first, last) = (places[*from], places[0], places[places.len() - 1]);
        let least = first.top - own.top;
        let most = last.top + last.height - own.top - own.height;
        (self.pointer - self.pressed + self.scrolled - scrolled).clamp(least, most)
    }

    /// The place it would take now: past every other block whose middle its own edge has crossed.
    fn target(&self, scrolled: Pixels) -> usize {
        let Some((from, places)) = &self.from else {
            return 0;
        };
        let own = places[*from];
        let top = own.top + self.off(scrolled);
        let crossed = |(at, place): &(usize, &Place)| {
            let edge = if at < from { top } else { top + own.height };
            at != from && place.top + place.height / 2. < edge
        };
        places.iter().enumerate().filter(crossed).count()
    }
}

/// How far the block taken `from` goes in all to be `to`, past the blocks between.
fn passed(places: &[Place], from: usize, to: usize) -> Pixels {
    let past = |range: std::ops::Range<usize>| {
        let lengths = places[range].iter().map(|place| place.height + px(GAP));
        lengths.fold(Pixels::ZERO, |sum, length| sum + length)
    };
    match to > from {
        true => past(from + 1..to + 1),
        false => -past(to..from),
    }
}

impl Reorder {
    /// Whether the press that just ended dragged a workspace rather than clicked it.
    pub fn dragged(&self) -> bool {
        self.moved
    }

    /// Whether a workspace is held to be dragged.
    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// Each block where the drag has it: the held one last, over the others, with its place kept open.
    pub fn arrange(&self, blocks: Vec<(String, Div)>, list: &ScrollHandle) -> Vec<AnyElement> {
        let mut over = None;
        let scrolled = list.offset().y;
        let held = self.held.as_ref();
        let taken = held.and_then(|held| Some((held, held.from.as_ref()?)));
        let mut arranged = Vec::with_capacity(blocks.len() + 1);
        for (at, (id, block)) in blocks.into_iter().enumerate() {
            let block = self.measured(&id, block);
            let Some((held, (from, places))) = taken else {
                arranged.push(self.settled(&id, block));
                continue;
            };
            let own = places[*from];
            if at == *from {
                arranged.push(div().flex_shrink_0().h(own.height).mb(px(GAP)).into_any_element());
                let top = own.top - list.bounds().top() - held.scrolled + held.off(scrolled);
                let block = block
                    .absolute()
                    .left(px(8.))
                    .right(px(8.))
                    .top(top)
                    .rounded(corner_px(6.))
                    .bg(color::sidebar());
                over = Some(block.into_any_element());
                continue;
            }
            let target = held.target(scrolled);
            let aside = match at < *from {
                true => target <= at,
                false => target >= at,
            };
            let slot = own.height + px(GAP);
            let slot = if at < *from { slot } else { -slot };
            let name = SharedString::from(format!("aside-{}-{id}", self.drags));
            let block = block.relative();
            arranged.push(
                motion::switch(block, name, (None, aside), move |block, at| block.top(slot * at)).into_any_element(),
            );
        }
        arranged.extend(over);
        arranged
    }

    fn measured(&self, id: &str, block: Div) -> Div {
        let (boxes, id) = (self.boxes.clone(), id.to_string());
        let measure = canvas(
            move |now, _, _| {
                boxes.borrow_mut().insert(id, now);
            },
            |_, (), _, _| {},
        );
        block.relative().mb(px(GAP)).child(measure.absolute().size_full())
    }

    fn settled(&self, id: &str, block: Div) -> AnyElement {
        let Some(landed) = self.landed.as_ref().filter(|landed| landed.id == id) else {
            return block.into_any_element();
        };
        let (off, name) = (landed.off, SharedString::from(format!("landed-{}", self.drags)));
        motion::switch(block, name, (Some(false), true), move |block, at| {
            block.top(off * (1. - at))
        })
        .into_any_element()
    }
}

impl Shell {
    fn hold_workspace(&mut self, id: String, at: Pixels, cx: &mut Context<Self>) {
        self.reorder.moved = false;
        self.reorder.held = Some(Held {
            id,
            pressed: at,
            pointer: at,
            scrolled: self.sidebar_keys.list.offset().y,
            from: None,
        });
        // What follows the pointer is only there once the sidebar is drawn again.
        cx.notify();
    }

    fn drag_workspace(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(held) = &mut self.reorder.held else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.reorder.held = None;
            return cx.notify();
        }
        held.pointer = event.position.y;
        if held.from.is_none() {
            if (held.pointer - held.pressed).abs() < px(SLACK) {
                return;
            }
            let boxes = self.reorder.boxes.borrow();
            let places = self.workspaces.iter().map(|entry| {
                let bounds = boxes.get(&entry.info.id)?;
                Some(Place {
                    top: bounds.top(),
                    height: bounds.size.height,
                })
            });
            let from = self.workspaces.iter().position(|entry| entry.info.id == held.id);
            held.from = from.zip(places.collect());
            self.reorder.drags += 1;
            self.reorder.moved = true;
            self.reorder.landed = None;
        }
        cx.notify();
    }

    fn drop_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(held) = self.reorder.held.take() else { return };
        let Some((from, places)) = &held.from else { return };
        let scrolled = self.sidebar_keys.list.offset().y;
        let to = held.target(scrolled);
        self.reorder.landed = Some(Landed {
            id: held.id.clone(),
            off: held.off(scrolled) - passed(places, *from, to),
        });
        self.move_workspace(*from, to, cx);
        cx.notify();
    }
}

/// Lets the workspace `id` be dragged by its header.
pub fn handle(header: Stateful<Div>, id: &str, cx: &mut Context<Shell>) -> Stateful<Div> {
    if touch() {
        return header;
    }
    let id = id.to_string();
    header.on_mouse_down(
        MouseButton::Left,
        cx.listener(move |shell, event: &MouseDownEvent, _, cx| {
            shell.hold_workspace(id.clone(), event.position.y, cx);
        }),
    )
}

/// Follows the pointer wherever it goes while a workspace is held.
pub fn follow(shell: &Shell, cx: &Context<Shell>) -> Option<impl IntoElement> {
    shell.reorder.held.as_ref()?;
    let shell = cx.weak_entity();
    let listen = move |shell: &WeakEntity<Shell>, window: &mut gpui_kit::Window| {
        let this = shell.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase.capture() {
                this.update(cx, |shell, cx| shell.drag_workspace(event, cx)).ok();
            }
        });
        let this = shell.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.capture() && event.button == MouseButton::Left {
                this.update(cx, |shell, cx| shell.drop_workspace(cx)).ok();
            }
        });
    };
    let listen = canvas(|_, _, _| {}, move |_, (), window, _| listen(&shell, window));
    Some(listen.absolute().size_0())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(pointer: f32) -> Held {
        let place = |top: f32, height: f32| Place {
            top: gpui_kit::px(top),
            height: gpui_kit::px(height),
        };
        Held {
            id: "b".into(),
            pressed: gpui_kit::px(60.),
            pointer: gpui_kit::px(pointer),
            scrolled: Pixels::ZERO,
            from: Some((1, vec![place(0., 40.), place(52., 100.), place(164., 40.)])),
        }
    }

    #[test]
    fn a_block_takes_the_place_whose_middle_it_crosses() {
        for (pointer, target) in [(60., 1), (25., 0), (40., 1), (93., 2), (70., 1), (-500., 0), (900., 2)] {
            assert_eq!(held(pointer).target(Pixels::ZERO), target, "{pointer}");
        }
    }

    #[test]
    fn a_block_stays_within_the_list_and_follows_its_scrolling() {
        assert_eq!(held(-500.).off(Pixels::ZERO), gpui_kit::px(-52.));
        assert_eq!(held(900.).off(Pixels::ZERO), gpui_kit::px(52.));
        assert_eq!(held(60.).off(gpui_kit::px(-20.)), gpui_kit::px(20.));
    }

    #[test]
    fn a_block_goes_as_far_as_the_blocks_it_passes() {
        let held = held(60.);
        let places = &held.from.as_ref().unwrap().1;
        assert_eq!(passed(places, 1, 1), Pixels::ZERO);
        assert_eq!(passed(places, 1, 0), -(gpui_kit::px(40.) + px(GAP)));
        assert_eq!(passed(places, 0, 2), gpui_kit::px(140.) + px(GAP) * 2.);
    }
}

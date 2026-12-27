//! Where Find's match is inside a call: the first text drawn with the words in it notes where they landed, so the box
//! it is in and then the conversation can scroll to them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels, ScrollHandle, StyledText,
    Window, point, size,
};

thread_local! {
    static SPOT: RefCell<Option<Spot>> = const { RefCell::new(None) };
}

/// A line's place in the window, once it is drawn.
type Line = Rc<Cell<Option<Bounds<Pixels>>>>;

/// The match's line, and the scrolling box it is in.
#[derive(Clone, Default)]
pub struct Spot {
    claimed: Rc<Cell<bool>>,
    line: Line,
    inside: Rc<RefCell<Option<ScrollHandle>>>,
}

/// Builds a call's row while listening for where the words are in it.
pub fn watch<T>(build: impl FnOnce() -> T) -> (T, Spot) {
    let spot = Spot::default();
    SPOT.set(Some(spot.clone()));
    let built = build();
    SPOT.set(None);
    (built, spot)
}

/// Told of every scrolling box as it is built, right after what it holds.
pub fn boxed(scroll: &ScrollHandle) {
    SPOT.with_borrow(|spot| {
        if let Some(spot) = spot.as_ref().filter(|spot| spot.claimed.get()) {
            spot.inside.borrow_mut().get_or_insert_with(|| scroll.clone());
        }
    });
}

impl Spot {
    /// What the conversation is to show, or none while the box still has to scroll to it; `row` when no text said
    /// the words.
    pub fn target(&self, row: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let Some(line) = self.line.get() else {
            return Some(row);
        };
        if let Some(scroll) = &*self.inside.borrow() {
            let (shown, offset) = (scroll.bounds(), scroll.offset());
            let y = scrolled(offset.y, scroll.max_offset().y, line, shown);
            if y != offset.y {
                scroll.set_offset(point(offset.x, y));
                return None;
            }
        }
        Some(line)
    }
}

/// How far a box is to be scrolled for `line` to show: as it is when it does, else with it a third of the way down.
fn scrolled(offset: Pixels, most: Pixels, line: Bounds<Pixels>, shown: Bounds<Pixels>) -> Pixels {
    if line.top() >= shown.top() && line.bottom() <= shown.bottom() {
        return offset;
    }
    let wanted = shown.top() + shown.size.height / 3.;
    (offset + wanted - line.top()).clamp(-most, Pixels::ZERO)
}

/// Text with the words marked in it, the first of them `first` bytes in.
pub struct Sought {
    text: StyledText,
    first: Option<(usize, Line)>,
}

impl Sought {
    pub fn new(text: StyledText, first: Option<usize>) -> Self {
        let line = SPOT.with_borrow(|spot| {
            let spot = spot.as_ref().filter(|_| first.is_some())?;
            (!spot.claimed.replace(true)).then(|| spot.line.clone())
        });
        Self {
            text,
            first: first.zip(line),
        }
    }
}

impl Element for Sought {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.text.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.prepaint(id, inspector, bounds, layout, window, cx);
        if let Some((first, line)) = &self.first {
            let layout = self.text.layout();
            let at = layout.position_for_index(*first);
            line.set(at.map(|at| Bounds::new(at, size(Pixels::ZERO, layout.line_height()))));
        }
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        crate::paths::hear(self.text.layout(), bounds, window);
        self.text.paint(id, inspector, bounds, layout, prepaint, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    fn line(top: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(top)), size(px(0.), px(20.)))
    }

    #[test]
    fn a_box_scrolls_only_for_a_line_it_hides_and_never_past_its_ends() {
        let shown = Bounds::new(point(px(0.), px(100.)), size(px(300.), px(300.)));
        let to = |offset: f32, top: f32| scrolled(px(offset), px(500.), line(top), shown);
        assert_eq!(to(-40., 150.), px(-40.), "in view already");
        assert_eq!(to(0., 500.), px(-300.), "a third of the way down");
        assert_eq!(to(0., 900.), px(-500.), "no further than its end");
        assert_eq!(to(-500., -390.), px(0.), "nor past its start");
    }
}

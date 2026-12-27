//! Where Find's match is inside a call: the first text drawn with the words in it notes where they landed, so the box
//! it is in and then the conversation can scroll to them.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Bounds, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, Pixels,
    ScrollHandle, SharedString, StyledText, Subscription, TextLayout, Window, fill, point, size,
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
    /// Its name and words, when they can be selected with the pointer.
    selected: Option<(ElementId, SharedString)>,
    /// How many empty lines follow it, which nothing else would copy.
    blanks: usize,
}

/// What selects a text, kept from frame to frame.
#[derive(Clone)]
pub struct Selecting {
    handle: TextSelectionHandle,
    copied: Rc<RefCell<String>>,
    _redraw: Rc<Subscription>,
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
            selected: None,
            blanks: 0,
        }
    }

    pub fn followed_by(mut self, blanks: usize) -> Self {
        self.blanks = blanks;
        self
    }

    /// Lets the pointer select it, on through whatever else can be selected after it. `said` is what it says.
    pub fn selectable(mut self, id: impl Into<ElementId>, said: impl Into<SharedString>) -> Self {
        self.selected = Some((id.into(), said.into()));
        self
    }

    fn selecting(&self, id: Option<&GlobalElementId>, window: &mut Window, cx: &mut App) -> Option<Selecting> {
        let (_, said) = self.selected.as_ref()?;
        window.with_element_state(id?, |kept: Option<Selecting>, window| {
            let kept = kept.unwrap_or_else(|| {
                let handle = TextSelectionHandle::new(said.clone(), cx);
                let copied = Rc::new(RefCell::new(String::new()));
                let copy = copied.clone();
                handle.copy_with(move |_| copy.borrow().clone(), cx);
                let redraw = Rc::new(handle.refresh_window_on_change(window, cx));
                Selecting {
                    handle,
                    copied,
                    _redraw: redraw,
                }
            });
            (Some(kept.clone()), kept)
        })
    }
}

/// Which parts of `run`, drawn over `area`, are selected.
fn selected(
    handle: &TextSelectionHandle,
    run: TextSelectionRun,
    area: Hitbox,
    window: &mut Window,
    cx: &mut App,
) -> Vec<Range<usize>> {
    let bounds = area.bounds;
    let place = TextSelectionRegistration::new(area, bounds)
        .with_text_bounds(vec![bounds])
        .with_rendered_element(handle, window, cx)
        .in_paint_order();
    handle.register(place, window, cx);
    let projection = handle.update_runs(&[run], cx);
    projection.ranges().iter().flatten().cloned().collect()
}

fn paint_selected(ranges: &[Range<usize>], layout: &TextLayout, window: &mut Window, cx: &App) {
    let (bounds, line, ink) = (layout.bounds(), layout.line_height(), cx.theme().selection);
    for range in ranges {
        let ends = (
            layout.position_for_index(range.start),
            layout.position_for_index(range.end),
        );
        let (Some(start), Some(end)) = ends else { continue };
        let (left, right) = (bounds.left(), bounds.right());
        let quads = match start.y == end.y {
            true => vec![(start, point(end.x, end.y + line))],
            false => vec![
                (start, point(right, start.y + line)),
                (point(left, start.y + line), point(right, end.y)),
                (point(left, end.y), point(end.x, end.y + line)),
            ],
        };
        for (from, to) in quads {
            window.paint_quad(fill(Bounds::from_corners(from, to), ink));
        }
    }
}

impl Element for Sought {
    type RequestLayoutState = Option<Selecting>;
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        self.selected.as_ref().map(|(id, _)| id.clone())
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
    ) -> (LayoutId, Option<Selecting>) {
        let selecting = self.selecting(id, window, cx);
        (self.text.request_layout(id, inspector, window, cx).0, selecting)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        selecting: &mut Option<Selecting>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Hitbox> {
        self.text.prepaint(id, inspector, bounds, &mut (), window, cx);
        if let Some((first, line)) = &self.first {
            let layout = self.text.layout();
            let at = layout.position_for_index(*first);
            line.set(at.map(|at| Bounds::new(at, size(Pixels::ZERO, layout.line_height()))));
        }
        selecting
            .is_some()
            .then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        selecting: &mut Option<Selecting>,
        area: &mut Option<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        crate::paths::hear(self.text.layout(), bounds, window);
        if let (Some(selecting), Some(area), Some((_, said))) = (selecting, area.take(), &self.selected) {
            let layout = self.text.layout();
            let run = TextSelectionRun::new(said.clone(), layout.clone(), bounds);
            let ranges = selected(&selecting.handle, run, area, window, cx);
            let mut copied: String = ranges.iter().map(|range| &said[range.clone()]).collect();
            if ranges.last().is_some_and(|range| range.end == said.len()) {
                copied.push_str(&"\n".repeat(self.blanks));
            }
            selecting.copied.replace(copied);
            paint_selected(&ranges, layout, window, cx);
        }
        self.text.paint(id, inspector, bounds, &mut (), &mut (), window, cx);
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

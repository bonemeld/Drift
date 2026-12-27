//! Text that may not fit its box: pointed at while it is cut off, it says the whole of itself.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    App, AppContext as _, Bounds, Div, Element, ElementId, EmptyView, GlobalElementId, InspectorElementId,
    InteractiveElement as _, LayoutId, ParentElement as _, Pixels, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, StyledText, Window, div,
};

use super::px;

pub trait Cut {
    /// Ends a truncating box with `text`, which it says whole when it had to cut it.
    fn cut(self, text: impl Into<SharedString>) -> Stateful<Div>;
}

impl Cut for Div {
    fn cut(self, text: impl Into<SharedString>) -> Stateful<Div> {
        let whole: SharedString = text.into();
        let short = Rc::new(Cell::new(false));
        let line = Line {
            text: StyledText::new(whole.clone()),
            whole: whole.clone(),
            short: short.clone(),
        };
        self.id(ElementId::Name(format!("cut-{whole}").into()))
            .tooltip(move |window, cx| {
                if !short.get() {
                    return cx.new(|_| EmptyView).into();
                }
                let whole = whole.clone();
                Tooltip::element(move |_, _| div().max_w(px(360.)).child(whole.clone())).build(window, cx)
            })
            .child(line)
    }
}

/// The text, noting as it is laid out whether all of it is there.
struct Line {
    text: StyledText,
    whole: SharedString,
    short: Rc<Cell<bool>>,
}

impl Element for Line {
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
        self.short.set(self.text.layout().text() != self.whole.as_ref());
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
        self.text.paint(id, inspector, bounds, layout, prepaint, window, cx);
    }
}

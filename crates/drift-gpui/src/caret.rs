//! The handle under the caret after a tap in the composer, for a finger to move it by. The kit draws only those at the
//! ends of selected text.

use gpui_kit::base::{POPUP_PRIORITY, SelectionEdge, TouchHandle, layer_priority};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::TextareaState;
use gpui_kit::{
    App, Bounds, Entity, Hitbox, HitboxBehavior, IntoElement, Pixels, Styled as _, TouchDragEvent, TouchPhase, Window,
    canvas, deferred,
};

pub fn handle(composer: &Entity<TextareaState>) -> impl IntoElement + use<> {
    let (seen, held) = (composer.clone(), composer.clone());
    let layer = canvas(
        move |_, window, cx| {
            let caret = place(&seen, cx)?;
            let hitbox = window.insert_hitbox(TouchHandle::caret_hit_bounds(caret), HitboxBehavior::BlockMouse);
            Some((caret, hitbox))
        },
        move |_, laid, window, cx| {
            if let Some((caret, _)) = &laid {
                TouchHandle::paint_caret(*caret, cx.theme().selection.alpha(1.), window);
            }
            follow(held, laid.map(|(_, hitbox)| hitbox), window);
        },
    );
    deferred(layer.absolute().size_0()).with_priority(layer_priority(POPUP_PRIORITY))
}

/// Where the caret is while it has a handle.
fn place(composer: &Entity<TextareaState>, cx: &App) -> Option<Bounds<Pixels>> {
    let composer = composer.read(cx);
    let caret = composer.touch_selection()?;
    let shown = caret.is_empty() && caret.is_edge_visible(SelectionEdge::End) && !composer.value().is_empty();
    shown.then(|| caret.end())
}

fn follow(composer: Entity<TextareaState>, hitbox: Option<Hitbox>, window: &mut Window) {
    window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
        if !phase.bubble() || window.default_prevented() {
            return;
        }
        let started = event.phase == TouchPhase::Started;
        let ours = match started {
            true => hitbox.as_ref().is_some_and(|hitbox| hitbox.is_hovered(window)),
            false => dragging(&composer, cx),
        };
        if !ours {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        composer.update(cx, |composer, cx| match event.phase {
            TouchPhase::Started => composer.begin_edge_drag(SelectionEdge::End, event.position, cx),
            TouchPhase::Moved => composer.update_edge_drag(event.position, cx),
            TouchPhase::Ended | TouchPhase::Cancelled => composer.end_edge_drag(cx),
        });
    });
}

fn dragging(composer: &Entity<TextareaState>, cx: &App) -> bool {
    let caret = composer.read(cx).touch_selection();
    caret.is_some_and(|caret| caret.is_empty() && caret.dragging().is_some())
}

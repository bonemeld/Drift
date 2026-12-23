//! The window opens where it was left: the same screen, spot, size and maximized, as long as that spot is still on
//! a screen.

use std::time::Duration;

use gpui_kit::{App, Bounds, Context, Pixels, Task, Window, WindowBounds, bounds, point, px, size};
use serde::{Deserialize, Serialize};

use crate::app::Shell;

/// Dragging moves the window every frame; its spot is kept once it settles.
const SETTLED: Duration = Duration::from_millis(500);
/// How much of the top edge, where the window is dragged from, must be on a screen.
const GRIP: (f32, f32) = (120., 16.);
pub const LEAST: (f32, f32) = (900., 560.);

/// Where the window was when not maximized, in points of the screen it was on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub screen: Option<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

/// `saved` on `screen`, shrunk to it when it is larger; none when too little of its top edge would be there.
fn fit(saved: Bounds<Pixels>, screen: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let grip = Bounds::new(saved.origin, size(saved.size.width, px(GRIP.1))).intersect(&screen);
    if grip.size.width < px(GRIP.0) || grip.size.height < px(GRIP.1 / 2.) {
        return None;
    }
    let length = |saved: Pixels, least: f32, room: Pixels| saved.max(px(least)).min(room);
    let fitted = size(
        length(saved.size.width, LEAST.0, screen.size.width),
        length(saved.size.height, LEAST.1, screen.size.height),
    );
    if fitted == saved.size {
        return Some(saved);
    }
    let end = screen.bottom_right() - point(fitted.width, fitted.height);
    let origin = point(
        saved.origin.x.min(end.x).max(screen.origin.x),
        saved.origin.y.min(end.y).max(screen.origin.y),
    );
    Some(Bounds::new(origin, fitted))
}

/// How to open the window as `saved`; none when no screen still has room for it there.
pub fn restored(saved: &Placement, cx: &App) -> Option<(WindowBounds, gpui_kit::DisplayId)> {
    let kept = bounds(point(px(saved.x), px(saved.y)), size(px(saved.width), px(saved.height)));
    let mut screens = cx.displays();
    // A screen has its own scale, so the one the spot was measured on is asked first.
    screens.sort_by_key(|screen| screen.uuid().ok().map(|id| id.to_string()) != saved.screen);
    screens.into_iter().find_map(|screen| {
        let spot = fit(kept, screen.visible_bounds())?;
        let opened = match saved.maximized {
            true => WindowBounds::Maximized(spot),
            false => WindowBounds::Windowed(spot),
        };
        Some((opened, screen.id()))
    })
}

fn placement(window: &Window, cx: &App) -> Placement {
    let (spot, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(spot) => (spot, false),
        WindowBounds::Maximized(spot) | WindowBounds::Fullscreen(spot) => (spot, true),
    };
    let screen = window.display(cx).and_then(|screen| screen.uuid().ok());
    Placement {
        screen: screen.map(|id| id.to_string()),
        x: spot.origin.x.into(),
        y: spot.origin.y.into(),
        width: spot.size.width.into(),
        height: spot.size.height.into(),
        maximized,
    }
}

impl Shell {
    /// Keeps where the window is each time it settles, and as it closes.
    pub fn follow_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let moved = cx.observe_window_bounds(window, |shell, window, cx| {
            shell.settling = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(SETTLED).await;
                this.update_in(cx, |shell, window, cx| shell.keep_window(window, cx))
                    .ok();
            }));
        });
        self.subscriptions.push(moved);
        let shell = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            shell.update(cx, |shell, cx| shell.keep_window(window, cx)).ok();
            true
        });
    }

    fn keep_window(&mut self, window: &Window, cx: &App) {
        let now = placement(window, cx);
        self.prefs.update(|prefs| prefs.window = Some(now));
    }
}

/// The wait for the window to settle.
pub type Settling = Option<Task<()>>;

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        bounds(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn a_window_opens_where_it_was_while_it_can_still_be_dragged_from_there() {
        let screen = at(0., 0., 1920., 1040.);
        let kept = at(100., 50., 1280., 820.);
        assert_eq!(fit(kept, screen), Some(kept));
        let hanging = at(1700., 900., 1280., 820.);
        assert_eq!(fit(hanging, screen), Some(hanging));
        assert_eq!(fit(at(1850., 50., 1280., 820.), screen), None);
        assert_eq!(fit(at(2500., 50., 1280., 820.), screen), None);
        assert_eq!(fit(at(100., -40., 1280., 820.), screen), None);
    }

    #[test]
    fn a_window_larger_than_its_screen_shrinks_onto_it() {
        let screen = at(1920., 0., 1280., 720.);
        assert_eq!(fit(at(2000., 100., 1900., 1000.), screen), Some(screen));
        assert_eq!(fit(at(2000., 0., 300., 200.), screen), Some(at(2000., 0., 900., 560.)));
    }
}

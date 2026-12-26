//! How large everything is: the interface's zoom, each area's text, the icons, and how round corners are. A view gives
//! the size it was designed at, and these give back what the user's sizes make of it.

use std::cell::Cell;

use gpui_kit::Pixels;
use serde::{Deserialize, Serialize};

pub const ZOOM: (f32, f32) = (0.5, 2.);
pub const TEXT: (f32, f32) = (0.8, 1.5);
/// Past this, icons press on the buttons around them.
pub const ICONS: (f32, f32) = (0.8, 1.4);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Corners {
    Sharp,
    #[default]
    Default,
    Round,
}

/// The user's sizes, each against the default of 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sizes {
    pub zoom: f32,
    /// The window's text wherever no area of its own is named.
    pub interface: f32,
    pub conversation: f32,
    pub sidebar: f32,
    pub composer: f32,
    pub settings: f32,
    pub icons: f32,
    pub corners: Corners,
}

impl Sizes {
    pub const DEFAULT: Self = Self {
        zoom: 1.,
        interface: 1.,
        conversation: 1.,
        sidebar: 1.,
        composer: 1.,
        settings: 1.,
        icons: 1.,
        corners: Corners::Default,
    };
}

impl Default for Sizes {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `value` within `range`, to a twentieth, so repeated steps do not drift.
pub fn settled(value: f32, (least, most): (f32, f32)) -> f32 {
    ((value * 20.).round() / 20.).clamp(least, most)
}

/// The parts of the window whose text has a size of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Interface,
    Conversation,
    Sidebar,
    Composer,
    Settings,
}

thread_local! {
    /// The sizes in use. Views are drawn on one thread, as colour is.
    static SIZES: Cell<Sizes> = const { Cell::new(Sizes::DEFAULT) };
    static SLIM: Cell<bool> = const { Cell::new(false) };
    static TOUCH: Cell<bool> = const { Cell::new(false) };
    /// The area being drawn.
    static AREA: Cell<Area> = const { Cell::new(Area::Interface) };
}

/// The window is a phone's: one thing at a time, over its whole width.
pub fn slim() -> bool {
    SLIM.with(Cell::get)
}

pub fn set_slim(slim: bool) {
    SLIM.with(|cell| cell.set(slim));
}

/// Fingers use the window: what a pointer would find by resting on something shows without it.
pub fn touch() -> bool {
    TOUCH.with(Cell::get)
}

pub fn set_touch(touch: bool) {
    TOUCH.with(|cell| cell.set(touch));
}

/// A length for a pointer, or the one a finger needs.
pub fn reach(pointer: f32, finger: f32) -> Pixels {
    px(if touch() { finger } else { pointer })
}

pub fn set_sizes(sizes: Sizes) {
    SIZES.with(|cell| cell.set(sizes));
}

fn sizes() -> Sizes {
    SIZES.with(Cell::get)
}

/// Draws `view` with the text of `area`.
pub fn within<T>(area: Area, view: impl FnOnce() -> T) -> T {
    let before = AREA.with(|cell| cell.replace(area));
    let drawn = view();
    AREA.with(|cell| cell.set(before));
    drawn
}

/// A length on the window for one the design gives.
pub fn px(length: f32) -> Pixels {
    gpui_kit::px(length * sizes().zoom)
}

/// The design's length for one measured on the window.
pub fn unscaled(length: Pixels) -> f32 {
    f32::from(length) / sizes().zoom
}

/// A size of text, or the height of its lines, in the area being drawn.
pub fn text_px(size: f32) -> Pixels {
    text_in(AREA.with(Cell::get), size)
}

pub fn text_in(area: Area, size: f32) -> Pixels {
    let sizes = sizes();
    let scale = match area {
        Area::Interface => sizes.interface,
        Area::Conversation => sizes.conversation,
        Area::Sidebar => sizes.sidebar,
        Area::Composer => sizes.composer,
        Area::Settings => sizes.settings,
    };
    px(size * scale)
}

pub fn icon_px(size: f32) -> Pixels {
    px(size * sizes().icons)
}

pub fn corner_px(radius: f32) -> Pixels {
    px(radius
        * match sizes().corners {
            Corners::Sharp => 0.5,
            Corners::Default => 1.,
            Corners::Round => 1.4,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every size of text the sources under `folder` ask for.
    fn asked(folder: &std::path::Path, sizes: &mut Vec<(String, f32)>) {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                asked(&path, sizes);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let named = text.split(".text_size(text_px(").skip(1);
            let named = named.filter_map(|rest| rest.split(')').next()?.parse().ok());
            sizes.extend(named.map(|size| (path.display().to_string(), size)));
        }
    }

    #[test]
    fn text_is_set_in_a_few_sizes() {
        const SIZES: [f32; 9] = [10., 11., 12., 13., 14., 16., 18., 24., 32.];
        let mut sizes = Vec::new();
        asked(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut sizes,
        );
        assert!(sizes.len() > 100);
        sizes.retain(|(_, size)| !SIZES.contains(size));
        assert!(sizes.is_empty(), "{sizes:?}");
    }

    #[test]
    fn sizes_follow_the_zoom_and_the_area_drawn() {
        set_sizes(Sizes {
            zoom: 2.,
            sidebar: 1.5,
            corners: Corners::Sharp,
            ..Sizes::DEFAULT
        });
        assert_eq!(px(10.), gpui_kit::px(20.));
        assert_eq!(unscaled(gpui_kit::px(20.)), 10.);
        assert_eq!(text_px(10.), gpui_kit::px(20.));
        assert_eq!(within(Area::Sidebar, || text_px(10.)), gpui_kit::px(30.));
        assert_eq!(text_px(10.), gpui_kit::px(20.));
        assert_eq!(corner_px(8.), gpui_kit::px(8.));
    }

    #[test]
    fn steps_do_not_drift() {
        let mut zoom = 1.;
        for _ in 0..3 {
            zoom = settled(zoom + 0.1, ZOOM);
        }
        assert_eq!(zoom, 1.3);
        assert_eq!(settled(9., ZOOM), 2.);
    }
}

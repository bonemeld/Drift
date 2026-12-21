//! Type: the two faces and the sizes text is set in, in pixels as the web app's rem steps came out.

use std::cell::RefCell;

use gpui_kit::SharedString;

pub const UI_FONT: &str = "Segoe UI Variable Text";
pub const CODE_FONT: &str = "Cascadia Code";
pub const CODE_SIZE: f32 = 13.;

thread_local! {
    /// The faces in use, the user's own or the defaults. Views are drawn on one thread, as colour is.
    static FACES: RefCell<(SharedString, SharedString)> =
        const { RefCell::new((SharedString::new_static(UI_FONT), SharedString::new_static(CODE_FONT))) };
}

/// Sets the faces; an empty or missing name keeps the default.
pub fn set_faces(ui: Option<&str>, code: Option<&str>) {
    let face = |name: Option<&str>, default: &'static str| match name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => SharedString::from(name.to_string()),
        None => SharedString::new_static(default),
    };
    FACES.with(|faces| *faces.borrow_mut() = (face(ui, UI_FONT), face(code, CODE_FONT)));
}

pub fn ui_font() -> SharedString {
    FACES.with(|faces| faces.borrow().0.clone())
}

pub fn code_font() -> SharedString {
    FACES.with(|faces| faces.borrow().1.clone())
}

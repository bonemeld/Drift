//! The window's own buttons: minimize, maximize or restore, and close, drawn as the web app draws them.

use std::borrow::Cow;

use gpui_kit::{
    InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window, WindowControlArea, div, svg,
};

use crate::design::{color, icon_px, px};

const FOLDER: &str = "caption/";
const DRAWINGS: [(&str, &str); 4] = [
    ("minimize", r#"<path d="M3 8h10"/>"#),
    ("maximize", r#"<rect x="4" y="4" width="8" height="8" rx="1"/>"#),
    (
        "restore",
        r#"<rect x="3" y="5.5" width="7.5" height="7.5" rx="1"/><path d="M5.5 5.5V4a1 1 0 0 1 1-1H12a1 1 0 0 1 1 1v5.5a1 1 0 0 1-1 1h-1.5"/>"#,
    ),
    ("close", r#"<path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/>"#),
];

/// The drawing at `path`, if it is one of these.
pub fn load(path: &str) -> Option<Cow<'static, [u8]>> {
    let name = path.strip_prefix(FOLDER)?;
    let (_, drawing) = DRAWINGS.iter().find(|(known, _)| *known == name)?;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.2">{drawing}</svg>"##
    );
    Some(Cow::Owned(svg.into_bytes()))
}

pub fn buttons(window: &Window) -> [impl IntoElement; 3] {
    let size = if window.is_maximized() { "restore" } else { "maximize" };
    [
        button("minimize", WindowControlArea::Min),
        button(size, WindowControlArea::Max),
        button("close", WindowControlArea::Close),
    ]
}

fn button(drawing: &'static str, area: WindowControlArea) -> impl IntoElement {
    let (behind, ink) = match area {
        WindowControlArea::Close => (color::danger(), gpui_kit::white()),
        _ => (color::raised(), color::ink()),
    };
    div()
        .id(drawing)
        .group(drawing)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(44.))
        .h_full()
        .window_control_area(area)
        .hover(move |button| button.bg(behind))
        .child(
            svg()
                .path(format!("{FOLDER}{drawing}"))
                .size(icon_px(14.))
                .text_color(color::ink_faint())
                .group_hover(drawing, move |icon| icon.text_color(ink)),
        )
}

#[cfg(test)]
mod tests {
    use super::load;

    #[test]
    fn each_button_has_its_drawing() {
        for name in ["minimize", "maximize", "restore", "close"] {
            let svg = load(&format!("caption/{name}")).expect(name);
            assert!(svg.starts_with(b"<svg") && svg.ends_with(b"</svg>"));
        }
        assert!(load("icons/x.svg").is_none());
    }
}

//! Picking a folder: with the system's dialog where the engine is on this computer, else from the engine's own folders,
//! one level at a time.

use drift_types::api::Folders;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, svg,
};

use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, corner_px, icon_px, px, text_px};
use crate::host::files;
use crate::i18n::t;
use crate::modal::Modal;

type Then = Box<dyn FnOnce(&mut Shell, String, &mut Window, &mut Context<Shell>)>;

/// The open dialog: where it is, and what the folder is for.
pub struct Picker {
    at: Option<Folders>,
    error: Option<String>,
    then: Then,
}

/// A folder inside `path`, written as `path` is.
fn inside(path: &str, name: &str) -> String {
    let mark = if path.contains('\\') { '\\' } else { '/' };
    format!("{}{mark}{name}", path.trim_end_matches(['\\', '/']))
}

impl Shell {
    /// Asks for a folder and hands it to `then`.
    pub fn choose_folder(
        &mut self,
        then: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = (!self.host.elsewhere()).then(|| files::pick_folder(cx)).flatten();
        let Some(picked) = picked else {
            return self.browse_folders(Box::new(then), window, cx);
        };
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = picked.await {
                this.update_in(cx, |this, window, cx| then(this, path, window, cx)).ok();
            }
        })
        .detach();
    }

    pub fn browse_folders(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let picker = Picker {
            at: None,
            error: None,
            then,
        };
        self.open_modal(Modal::Folders(picker), None, window, cx);
        self.show_folder(None, cx);
    }

    fn show_folder(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let read = client.folders(path.as_deref()).await;
            this.update(cx, |this, cx| {
                let Some(Modal::Folders(picker)) = &mut this.modal.open else {
                    return;
                };
                match read {
                    Ok(folders) => (picker.at, picker.error) = (Some(folders), None),
                    Err(error) => picker.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn use_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Folders(picker)) = self.modal.open.take() else {
            return;
        };
        self.modal.closed = true;
        if let Some(at) = picker.at {
            (picker.then)(self, at.path, window, cx);
        }
        cx.notify();
    }
}

fn line(id: usize, icon: &'static str, name: &str, to: String, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .id(("folder", id))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(10.))
        .rounded(corner_px(6.))
        .px(px(8.))
        .py(px(7.))
        .cursor_pointer()
        .hover(|row| row.bg(color::raised()))
        .child(
            svg()
                .path(icon)
                .flex_shrink_0()
                .size(icon_px(16.))
                .text_color(color::ink_faint()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(text_px(13.))
                .child(name.to_string()),
        )
        .on_click(cx.listener(move |shell, _, _, cx| shell.show_folder(Some(to.clone()), cx)))
        .into_any_element()
}

fn lines(at: &Folders, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let up = at
        .parent
        .as_ref()
        .map(|parent| ("icons/arrow-up.svg", t("drift.folders.up"), parent.clone()));
    // Another drive is reached from the top of this one.
    let roots = at.roots.iter().filter(|root| at.parent.is_none() && **root != at.path);
    let inner = at.folders.iter().map(|name| (name, inside(&at.path, name)));
    up.into_iter()
        .chain(roots.map(|root| ("icons/hard-drive.svg", root.as_str(), root.clone())))
        .chain(inner.map(|(name, path)| ("icons/folder.svg", name.as_str(), path)))
        .enumerate()
        .map(|(id, (icon, name, to))| line(id, icon, name, to, cx))
        .collect()
}

pub fn render(picker: &Picker, cx: &mut Context<Shell>) -> AnyElement {
    let path = picker.at.as_ref().map_or_else(String::new, |at| at.path.clone());
    let rows = picker.at.as_ref().map(|at| lines(at, cx));
    let heading = div()
        .flex_shrink_0()
        .border_b_1()
        .border_color(color::edge())
        .px(px(16.))
        .py(px(12.))
        .child(
            div()
                .text_size(text_px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t("drift.folders.title")),
        )
        .child(
            div()
                .mt(px(2.))
                .text_size(text_px(12.))
                .text_color(color::ink_faint())
                .child(path),
        );
    let error = picker.error.as_ref().map(|error| {
        div()
            .px(px(8.))
            .py(px(7.))
            .text_size(text_px(12.))
            .text_color(color::danger())
            .child(error.clone())
    });
    let actions = div()
        .flex()
        .flex_shrink_0()
        .justify_end()
        .gap(px(8.))
        .border_t_1()
        .border_color(color::edge())
        .px(px(16.))
        .py(px(12.))
        .child(
            control::button("folders-cancel", t("common.cancel"), Tone::Plain)
                .on_click(cx.listener(|shell, _, _, cx| shell.close_modal(cx))),
        )
        .child(
            control::button("folders-use", t("drift.folders.use"), Tone::Primary)
                .on_click(cx.listener(|shell, _, window, cx| shell.use_folder(window, cx))),
        );
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .child(heading)
        .child(
            div()
                .id("folders-list")
                .flex()
                .flex_col()
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .p(px(8.))
                .children(error)
                .children(rows.into_iter().flatten()),
        )
        .child(actions)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::inside;

    #[test]
    fn a_folder_inside_is_written_as_its_parent_is() {
        assert_eq!(inside(r"C:\", "Users"), r"C:\Users");
        assert_eq!(inside(r"C:\Users", "Kyle"), r"C:\Users\Kyle");
        assert_eq!(inside("/", "home"), "/home");
        assert_eq!(inside("/home", "kyle"), "/home/kyle");
    }
}

//! A changing call's right-click menu: open each file it changed, or open it at its first change.

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{Entity, ParentElement as _, Styled as _, div};

use super::{Transcript, TranscriptEvent};
use crate::design::{color, px, text_px};
use crate::i18n::{t, t_with};
use crate::tools::Call;

/// A file a call changed: where it is, how to name it, and the line of its first change.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    path: String,
    label: String,
    line: u32,
}

/// The line a unified diff first adds or takes away at, in the file as it is now.
fn first_changed_line(diff: &str) -> u32 {
    let mut line: Option<u32> = None;
    for row in diff.lines() {
        if let Some(hunk) = row.strip_prefix("@@ -") {
            let start = hunk.split_once(" +").map(|(_, after)| after);
            let number = start.and_then(|after| after.split([',', ' ']).next()?.parse::<u32>().ok());
            line = number.map(|number| number.max(1));
            continue;
        }
        let Some(at) = line.as_mut() else {
            continue;
        };
        match row.as_bytes().first() {
            Some(b'+' | b'-') => return *at,
            Some(b' ') => *at += 1,
            _ => {}
        }
    }
    line.unwrap_or(1)
}

/// The files a finished edit, write or patch changed, with where each change starts.
pub fn targets(call: &Call) -> Vec<Target> {
    let target = |path: &str, label: &str, line: u32| Target {
        path: path.to_string(),
        label: label.to_string(),
        line,
    };
    match call.name {
        "write" => {
            let path = call.text("filePath");
            (!path.is_empty()).then(|| target(path, path, 1)).into_iter().collect()
        }
        "edit" => {
            let path = call.text("filePath");
            let line = first_changed_line(call.diff().unwrap_or_default());
            (!path.is_empty())
                .then(|| target(path, path, line))
                .into_iter()
                .collect()
        }
        "apply_patch" => call
            .file_changes()
            .iter()
            .filter(|change| change.kind != "delete")
            .map(|change| {
                let moved = change.extra.get("movePath").and_then(|path| path.as_str());
                let path = moved.unwrap_or(&change.file_path);
                let label = match change.relative_path.as_str() {
                    "" => path,
                    relative => relative,
                };
                target(path, label, first_changed_line(&change.patch))
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The menu for `targets`: Open and Open at change for each, the rest after a line.
pub fn menu(menu: PopupMenu, targets: &[Target], entity: &Entity<Transcript>) -> PopupMenu {
    let several = targets.len() > 1;
    targets.iter().enumerate().fold(menu, |menu, (index, file)| {
        let open = match several {
            true => t_with("drift.tool.openNamed", &[("file", &file.label)]),
            false => t("drift.tool.openFile").to_string(),
        };
        let at_change = match several {
            true => t_with("drift.tool.openNamedAtChange", &[("file", &file.label)]),
            false => t("drift.tool.openAtChange").to_string(),
        };
        let line = t_with("drift.tool.line", &[("line", &file.line.to_string())]);
        let opens = |line: Option<u32>| {
            let (entity, path) = (entity.clone(), file.path.clone());
            move |_: &gpui_kit::ClickEvent, _: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                let event = TranscriptEvent::OpenFile {
                    path: path.clone(),
                    line,
                };
                entity.update(cx, |_, cx| cx.emit(event));
            }
        };
        let menu = match index {
            0 => menu,
            _ => menu.separator(),
        };
        menu.item(crate::menus::entry(open).on_click(opens(None))).item(
            PopupMenuItem::element(move |_, _| {
                div()
                    .flex()
                    .w_full()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().truncate().child(at_change.clone()))
                    .child(
                        div()
                            .text_size(text_px(12.))
                            .text_color(color::ink_faint())
                            .child(line.clone()),
                    )
            })
            .on_click(opens(Some(file.line))),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_change_is_found_past_its_context() {
        assert_eq!(first_changed_line("@@ -10,4 +12,5 @@\n a\n b\n+c\n d"), 14);
        assert_eq!(first_changed_line("@@ -0,0 +1 @@\n+new"), 1);
        assert_eq!(first_changed_line(""), 1);
    }
}

//! At the end of a turn, the files it and its subagents changed, each with how much, and Undo for the whole turn.

use std::time::Duration;

use drift_types::session::{MessageWithParts, Part, Role, ToolStatus};
use drift_types::task::WorkerEdit;
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, svg,
};

use super::note::rides;
use super::{Scene, Transcript, TranscriptEvent, Undo, message};
use crate::design::{Cut as _, color, control, corner_px, icon_px, px, text_px, type_};
use crate::i18n::t_with;
use crate::tools::{Call, file_name};

/// How long Undo waits for its confirming click before it asks again.
const CONFIRM: Duration = Duration::from_millis(4000);

/// One file a turn changed, with how much; `by` names the subagent that changed it.
#[derive(Debug, PartialEq)]
struct Edited {
    path: String,
    name: String,
    additions: usize,
    deletions: usize,
    by: Option<String>,
}

/// A message that goes on with the turn before it: a reply, or a user message holding only the engine's notices.
fn continues_turn(message: &MessageWithParts) -> bool {
    message.info.role == Role::Assistant
        || (!message.parts.is_empty()
            && message
                .parts
                .iter()
                .all(|row| rides(&row.part) || matches!(row.part, Part::Nudge { .. })))
}

/// Whether the message at `index` is a turn's last reply, once that reply is written and the turn no longer runs.
pub(super) fn ends_turn(messages: &[MessageWithParts], index: usize, running: bool) -> bool {
    let rest = &messages[index + 1..];
    let same_turn = rest.iter().take_while(|next| continues_turn(next)).count();
    let last_reply = rest[..same_turn].iter().all(|next| next.info.role == Role::User);
    let running_on = running && same_turn == rest.len();
    last_reply && messages[index].info.finished_at.is_some() && !running_on
}

impl Transcript {
    /// Where the turn ending at `end` starts: the first message after its prompt.
    fn turn_start(&self, end: usize) -> usize {
        let mut start = end;
        while start > 0 && continues_turn(&self.messages[start - 1]) {
            start -= 1;
        }
        start
    }

    /// The reply that ends the turn `index` is in.
    pub(super) fn turn_end(&self, index: usize) -> usize {
        let mut end = index;
        while end + 1 < self.messages.len() && continues_turn(&self.messages[end + 1]) {
            end += 1;
        }
        end
    }

    /// The files the turn ending at `end` and its subagents changed, in the order they were first changed.
    fn edited(&self, start: usize, end: usize) -> Vec<Edited> {
        let mut files: Vec<Edited> = Vec::new();
        let mut add = |path: &str, label: &str, additions: usize, deletions: usize, by: Option<&str>| {
            let key = path.replace('\\', "/").to_lowercase();
            let same = |file: &Edited| file.by.as_deref() == by && file.path.replace('\\', "/").to_lowercase() == key;
            match files.iter_mut().find(|file| same(file)) {
                Some(file) => {
                    file.additions += additions;
                    file.deletions += deletions;
                }
                None => files.push(Edited {
                    path: path.to_string(),
                    name: file_name(label),
                    additions,
                    deletions,
                    by: by.map(str::to_string),
                }),
            }
        };
        let rows = self.messages[start..=end].iter().flat_map(|message| &message.parts);
        let mut workers: Vec<(&str, String, &[WorkerEdit])> = Vec::new();
        for row in rows {
            if let Some((session, name, edits)) = self.worker_of(&row.part) {
                // A continued subagent's later record holds every edit its transcript made by then.
                match workers.iter_mut().find(|worker| worker.0 == session) {
                    Some(worker) => worker.2 = edits,
                    None => workers.push((session, name, edits)),
                }
                continue;
            }
            let Some(call) = Call::of(&row.part) else {
                continue;
            };
            for (path, label, additions, deletions) in call_changes(&call) {
                add(path, label, additions, deletions, None);
            }
        }
        for (_, name, edits) in workers {
            for edit in edits {
                add(&edit.path, &edit.path, edit.additions, edit.deletions, Some(&name));
            }
        }
        files
    }

    /// The subagent an ended `task` call ran, by its transcript, named by the call, with the files it changed.
    fn worker_of<'a>(&'a self, part: &'a Part) -> Option<(&'a str, String, &'a [WorkerEdit])> {
        let Part::ToolCall {
            name,
            call_id,
            status,
            input,
            ..
        } = part
        else {
            return None;
        };
        if name != "task" || !matches!(status, ToolStatus::Done | ToolStatus::Error) {
            return None;
        }
        let task = self
            .tasks
            .iter()
            .filter(|task| &task.call_id == call_id)
            .max_by_key(|task| task.created_at)?;
        let called = input["description"].as_str().map(str::to_string);
        Some((
            task.session_id.as_str(),
            called.unwrap_or_else(|| task.description.clone()),
            task.edits.as_deref().unwrap_or_default(),
        ))
    }
}

/// Each file a finished editing call changed: its path, the name to show, and the lines it added and took away.
fn call_changes<'a>(call: &Call<'a>) -> Vec<(&'a str, &'a str, usize, usize)> {
    if call.status != ToolStatus::Done || !matches!(call.name, "edit" | "write" | "apply_patch") {
        return Vec::new();
    }
    let changes = call.file_changes();
    if changes.is_empty() {
        let path = call.text("filePath");
        let diff = call.diff().filter(|diff| !path.is_empty() && !diff.trim().is_empty());
        return diff
            .map(|diff| {
                let (additions, deletions) = counted(diff);
                (path, path, additions, deletions)
            })
            .into_iter()
            .collect();
    }
    changes
        .iter()
        .map(|change| {
            let label = match change.relative_path.as_str() {
                "" => change.file_path.as_str(),
                relative => relative,
            };
            (change.file_path.as_str(), label, change.additions, change.deletions)
        })
        .collect()
}

/// How many lines a unified diff adds and takes away.
fn counted(diff: &str) -> (usize, usize) {
    let body = diff
        .lines()
        .filter(|line| !line.starts_with("+++") && !line.starts_with("---"));
    body.fold((0, 0), |(added, removed), line| match line.as_bytes().first() {
        Some(b'+') => (added + 1, removed),
        Some(b'-') => (added, removed + 1),
        _ => (added, removed),
    })
}

fn counts(additions: usize, deletions: usize) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .gap(px(4.))
        .font_family(type_::code_font())
        .text_size(text_px(12.))
        .child(div().text_color(color::ok()).child(format!("+{additions}")))
        .child(div().text_color(color::danger()).child(format!("-{deletions}")))
        .into_any_element()
}

/// The files the card lists before See all.
const SHOWN_FILES: usize = 3;

fn file_row(scene: &Scene, prompt: Option<&str>, file: &Edited) -> AnyElement {
    let by = file.by.as_ref().map(|name| {
        div()
            .min_w_0()
            .truncate()
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .cut(t_with("drift.editedFiles.by", &[("name", name)]))
    });
    let row = div()
        .id(SharedString::from(format!(
            "edited-{}-{}",
            file.by.as_deref().unwrap_or_default(),
            file.path
        )))
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .rounded(corner_px(6.))
        .px(px(8.))
        .py(px(4.))
        .child(
            svg()
                .path("icons/file-text.svg")
                .size(icon_px(16.))
                .flex_shrink_0()
                .text_color(color::ink_faint()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(color::ink_muted())
                .child(file.name.clone()),
        )
        .children(by)
        .child(div().flex_1())
        .child(counts(file.additions, file.deletions));
    let row = match prompt {
        Some(prompt) => opens_review(scene, row, prompt, Some(file.path.clone())),
        None => row,
    };
    let path = file.path.clone();
    let row = row.on_mouse_down(MouseButton::Left, move |event, _, cx| {
        if event.click_count == 2 {
            crate::paths::copy(&path, cx);
        }
    });
    control::hinted(row, file.path.clone()).into_any_element()
}

/// A row that opens the review panel on the turn, at `focus` when given.
fn opens_review(
    scene: &Scene,
    row: gpui_kit::Stateful<gpui_kit::Div>,
    prompt: &str,
    focus: Option<String>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let (entity, message_id) = (scene.entity.clone(), prompt.to_string());
    row.cursor_pointer()
        .hover(|row| row.bg(color::hover()))
        .on_click(move |_, _, cx| {
            let event = TranscriptEvent::Review {
                message_id: message_id.clone(),
                focus: focus.clone(),
            };
            entity.update(cx, |_, cx| cx.emit(event));
        })
}

/// The card under the reply at `index` that ends its turn; none when the turn changed no file.
pub fn card(scene: &Scene, index: usize) -> Option<AnyElement> {
    let transcript = scene.transcript;
    let start = transcript.turn_start(index);
    let files = transcript.edited(start, index);
    if files.is_empty() {
        return None;
    }
    let (additions, deletions) = files.iter().fold((0, 0), |(added, removed), file| {
        (added + file.additions, removed + file.deletions)
    });
    let key = match files.len() {
        1 => "drift.editedFiles.title.one",
        _ => "drift.editedFiles.title.other",
    };
    let title = t_with(key, &[("count", &files.len().to_string())]);
    let prompt = start
        .checked_sub(1)
        .map(|prompt| &transcript.messages[prompt])
        .filter(|prompt| prompt.info.role == Role::User);
    let undo = prompt.map(|prompt| undo_button(scene, prompt));
    let prompt_id = prompt.map(|prompt| prompt.info.id.as_str());
    let rows = files
        .iter()
        .take(SHOWN_FILES)
        .map(|file| file_row(scene, prompt_id, file));
    let see_all = prompt_id.filter(|_| files.len() > SHOWN_FILES).map(|prompt| {
        let button = div()
            .id(SharedString::from(format!("edited-all-{prompt}")))
            .rounded(corner_px(6.))
            .px(px(8.))
            .py(px(4.))
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(t_with(
                "drift.editedFiles.seeAll",
                &[("count", &files.len().to_string())],
            ));
        opens_review(scene, button, prompt, None)
    });

    Some(
        div()
            .flex()
            .flex_col()
            .mt(px(12.))
            .rounded(corner_px(10.))
            .border_1()
            .border_color(color::edge().opacity(0.7))
            .bg(color::surface().opacity(0.5))
            .p(px(6.))
            .text_size(text_px(13.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .px(px(8.))
                    .py(px(4.))
                    .child(div().min_w_0().truncate().text_color(color::ink_muted()).child(title))
                    .child(counts(additions, deletions))
                    .child(div().flex_1())
                    .children(undo),
            )
            .children(rows)
            .children(see_all)
            .into_any_element(),
    )
}

/// Undo for the whole turn: a first click asks to be sure, a second within a few seconds goes back to its prompt.
fn undo_button(scene: &Scene, prompt: &MessageWithParts) -> AnyElement {
    let key = format!("undo-turn-{}", prompt.info.id);
    let confirming = scene.transcript.flashing(&key);
    let (entity, id, restored) = (scene.entity.clone(), prompt.info.id.clone(), message::text(prompt));
    let label = match confirming {
        true => "drift.editedFiles.confirm",
        false => "drift.editedFiles.undo",
    };
    let button = div()
        .id(SharedString::from(key.clone()))
        .flex_shrink_0()
        .rounded(corner_px(4.))
        .px(px(6.))
        .py(px(2.))
        .text_size(text_px(12.))
        .cursor_pointer()
        .map(|button| match confirming {
            true => button
                .text_color(color::danger())
                .hover(|button| button.bg(color::hover())),
            false => button
                .text_color(color::ink_faint())
                .hover(|button| button.bg(color::hover()).text_color(color::ink())),
        })
        .child(crate::i18n::t(label))
        .on_click(move |_, _, cx| {
            entity.update(cx, |transcript, cx| {
                if !confirming {
                    return transcript.flash(key.clone(), CONFIRM, cx);
                }
                transcript.unflash(cx);
                cx.emit(TranscriptEvent::Revert(Undo {
                    message_id: id.clone(),
                    keep_files: false,
                    text: restored.clone(),
                }));
            });
        });
    control::hinted(button, crate::i18n::t("drift.editedFiles.undoHint")).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_counts_its_lines() {
        assert_eq!(
            counted("--- a/x\n+++ b/x\n@@ -1 +1,2 @@\n-old\n+new\n+more\n same"),
            (2, 1)
        );
    }

    #[test]
    fn a_turn_goes_on_past_what_the_engine_tells_it() {
        let message = |id: &str, role: &str, parts: serde_json::Value| -> MessageWithParts {
            serde_json::from_value(serde_json::json!({
                "id": id, "sessionId": "s", "role": role, "status": "done", "cost": 0.0, "createdAt": 0,
                "finishedAt": 1, "usage": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
                "parts": parts,
            }))
            .unwrap()
        };
        let part = |id: &str, part: serde_json::Value| {
            let mut row = serde_json::json!({ "id": id, "messageId": id, "sessionId": "s" });
            row.as_object_mut().unwrap().extend(part.as_object().unwrap().clone());
            serde_json::json!([row])
        };
        let nudge = part("n", serde_json::json!({ "type": "nudge", "text": "Go on." }));
        let typed = part("t", serde_json::json!({ "type": "text", "text": "And this?" }));
        let reply = |id: &str| message(id, "assistant", serde_json::json!([]));
        let ends = |messages: &[MessageWithParts], running| -> Vec<usize> {
            let replies = (0..messages.len()).filter(|at| messages[*at].info.role == Role::Assistant);
            replies.filter(|at| ends_turn(messages, *at, running)).collect()
        };

        let mut messages = vec![
            message("a", "user", typed.clone()),
            reply("b"),
            message("c", "user", nudge.clone()),
            reply("d"),
        ];
        assert_eq!(ends(&messages, true), [] as [usize; 0]);
        assert_eq!(ends(&messages, false), [3]);

        messages.push(message("e", "user", nudge));
        assert_eq!(ends(&messages, true), [] as [usize; 0]);
        assert_eq!(ends(&messages, false), [3]);

        messages.push(message("f", "user", typed));
        assert_eq!(ends(&messages, true), [3]);
    }
}

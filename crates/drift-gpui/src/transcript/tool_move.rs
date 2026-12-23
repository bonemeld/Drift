//! A call's move from its row's header: a command or subagent the running turn waits for goes on in the background,
//! and one the turn left there can be waited for again.

use drift_engine::background::ProcessState;
use drift_engine::session::tasks::{Mode, TaskRecord, TaskState};
use drift_types::session::{Part, PartRow, ToolStatus};
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div,
};

use super::{Scene, TranscriptEvent};
use crate::design::{color, control, corner_px, px, text_px};
use crate::i18n::t;
use crate::tools::Call;

enum Move {
    Background,
    Front {
        process: Option<String>,
        task: Option<String>,
    },
}

fn chosen(scene: &Scene, call: &Call, task: Option<&TaskRecord>) -> Option<Move> {
    if !scene.transcript.running {
        return None;
    }
    match call.name {
        "bash" => match call.meta.and_then(|meta| meta.process_id.as_deref()) {
            Some(id) => scene
                .transcript
                .process(id)
                .filter(|process| process.state == ProcessState::Running)
                .map(|process| Move::Front {
                    process: Some(process.id.clone()),
                    task: None,
                }),
            None => {
                (call.status == ToolStatus::Running && call.input["background"] != true).then_some(Move::Background)
            }
        },
        "task" => {
            let task = task?;
            let working = matches!(task.state, TaskState::Running | TaskState::Waiting);
            match task.mode {
                Mode::Background => (working || task.state == TaskState::Queued).then(|| Move::Front {
                    process: None,
                    task: Some(task.id.clone()),
                }),
                _ => (working && scene.transcript.sibling).then_some(Move::Background),
            }
        }
        _ => None,
    }
}

/// "To background" or "To front" in a call's header when the call can move now; `what` names it in the notice.
pub(super) fn button(
    scene: &Scene,
    row: &PartRow,
    call: &Call,
    task: Option<&TaskRecord>,
    what: &str,
) -> Option<AnyElement> {
    let Part::ToolCall { call_id, .. } = &row.part else {
        return None;
    };
    let chosen = chosen(scene, call, task)?;
    let (label, hint) = match chosen {
        Move::Background => ("drift.front.background", "drift.front.backgroundHint"),
        Move::Front { .. } => ("drift.front.front", "drift.front.frontHint"),
    };
    let event = match chosen {
        Move::Background => TranscriptEvent::ToBackground {
            call_id: call_id.clone(),
        },
        Move::Front { process, task } => TranscriptEvent::ToFront {
            process_id: process,
            task_id: task,
            what: what.to_string(),
        },
    };
    let entity = scene.entity.clone();
    let button = div()
        .id(SharedString::from(format!("move-{}", row.id)))
        .flex_shrink_0()
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::edge())
        .px(px(6.))
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .cursor_pointer()
        .hover(|button| {
            button
                .border_color(color::accent().opacity(0.5))
                .text_color(color::ink())
        })
        .child(t(label))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            entity.update(cx, |_, cx| cx.emit(event.clone()));
        });
    Some(control::hinted(button, t(hint)).into_any_element())
}

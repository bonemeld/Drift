//! Made-up states drawn for a snapshot (`--stage`), so a view can be looked at without a model or a user making it.
//! Most wait until the engine's first answer is in, so it does not overwrite them.

use std::time::Duration;

use gpui_kit::{Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Window, point, px};

use crate::app::Shell;

/// Long enough for the hello and the first reads to land.
const SETTLED: Duration = Duration::from_millis(1200);

pub fn run(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(stage) = shell.stage.clone() else {
        return;
    };
    shell.stage_picker(window, cx);
    match stage.as_str() {
        "open" => shell.transcript.update(cx, |transcript, _| transcript.open_all = true),
        _ => {
            if let Some(files) = stage.strip_prefix("attach=") {
                shell.attach_paths(files.split(';').map(std::path::PathBuf::from).collect(), cx);
            }
        }
    }
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(SETTLED).await;
        this.update_in(cx, |shell, window, cx| settled(shell, &stage, window, cx))
            .ok();
    })
    .detach();
}

/// `/draft`, `@draft`, `search=words`, `archive`, `workers`, `queue`, `queue-edit`, `rename`, `edit-workspace`, `remove-workspace`,
/// `hover=X,Y` and `rclick=X,Y` (window points, as the snapshot's pixels).
fn settled(shell: &mut Shell, stage: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let open = shell.open_session(cx);
    let workspace = shell.workspaces.first().map(|entry| entry.info.id.clone());
    match stage {
        _ if stage.starts_with(['/', '@']) => {
            shell.set_draft(stage, None, window, cx);
            shell.mention_edited(window, cx);
        }
        "workers" => shell.stage_workers(cx),
        "queue" | "queue-edit" => {
            if let Some(session) = open {
                shell.queue.stage(stage, &session, window, cx);
            }
        }
        _ if stage.starts_with("search=") => {
            shell.toggle_search(window, cx);
            shell.stage_search(&stage["search=".len()..], window, cx);
        }
        "archive" => shell.open_archive(window, cx),
        "rename" => {
            if let Some(session) = open {
                shell.start_rename(session, window, cx);
            }
        }
        "edit-workspace" | "remove-workspace" => {
            if let Some(workspace) = workspace {
                shell.stage_modal(stage, workspace, window, cx);
            }
        }
        _ => pointer(stage, window, cx),
    }
    cx.notify();
}

/// `hover=X,Y` rests the pointer there; `rclick=X,Y` also right-clicks, opening a context menu.
fn pointer(stage: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let Some((what, at)) = stage.split_once('=') else {
        return;
    };
    let Some((x, y)) = at
        .split_once(',')
        .and_then(|(x, y)| Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?)))
    else {
        return;
    };
    let position = point(px(x), px(y));
    let rest = MouseMoveEvent {
        position,
        pressed_button: None,
        modifiers: Default::default(),
    };
    window.dispatch_event(PlatformInput::MouseMove(rest), cx);
    if what == "rclick" {
        let down = MouseDownEvent {
            button: MouseButton::Right,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        };
        window.dispatch_event(PlatformInput::MouseDown(down), cx);
        let up = MouseUpEvent {
            button: MouseButton::Right,
            position,
            modifiers: Default::default(),
            click_count: 1,
        };
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
    }
}

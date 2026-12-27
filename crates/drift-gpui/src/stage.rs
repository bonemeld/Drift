//! Made-up states drawn for a snapshot (`--stage`), so a view can be looked at without a model or a user making it.
//! Most wait until the engine's first answer is in, so it does not overwrite them; `a+b` draws one after the other.

use std::time::Duration;

use gpui_kit::{
    App, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta,
    ScrollEvent, ScrollSource, TouchEvent, TouchId, TouchPhase, Window, point, px,
};

use crate::app::Shell;

/// Long enough for the hello and the first reads to land.
const SETTLED: Duration = Duration::from_millis(1200);
/// Between the stages of `a+b`, so each acts on what the one before it drew.
const STEP: Duration = Duration::from_millis(400);

/// A made-up picture over the window.
fn stage_lightbox(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let picture = image::RgbaImage::from_fn(640, 400, |x, y| image::Rgba([(x / 3) as u8, (y / 2) as u8, 160, 255]));
    let mut png = Vec::new();
    if image::DynamicImage::ImageRgba8(picture)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .is_err()
    {
        return;
    }
    let shown = crate::lightbox::Shown {
        source: crate::lightbox::Source::Encoded(std::sync::Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            png,
        ))),
        name: Some("gradient.png".into()),
        mime: Some("image/png".into()),
    };
    shell.open_lightbox(shown, window, cx);
}

fn stage_request(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let asking = drift_remote::Prompt {
        id: "staged".into(),
        name: "Pixel 9".into(),
        code: "418 207".into(),
        address: "192.168.1.30".into(),
        expires_at: i64::MAX,
    };
    shell.take_requests(vec![asking], window, cx);
}

pub fn run(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(stage) = shell.stage.clone() else {
        return;
    };
    shell.stage_picker(window, cx);
    for part in stage.split('+') {
        match part {
            "open" => shell.transcript.update(cx, |transcript, _| transcript.open_all = true),
            _ => {
                if let Some(files) = part.strip_prefix("attach=") {
                    shell.attach_paths(files.split(';').map(std::path::PathBuf::from).collect(), cx);
                }
            }
        }
    }
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(SETTLED).await;
        for part in stage.split('+') {
            this.update_in(cx, |shell, window, cx| settled(shell, part, window, cx))
                .ok();
            cx.background_executor().timer(STEP).await;
        }
    })
    .detach();
}

/// `/draft`, `@draft`, `key=ctrl-.` (a shortcut), `type=words`, `provider=id` (its Settings row open), `preview=PATH#LINE`, `search=words`, `find=words,STEPS` (that many matches back), `aside`, `shell`, `archive`, `dividers`, `reasoning`, `retry`, `thinking`, `waits`, `workers`, `docks`, `debug`, `remote` (its page with devices), `request` (a device asking to connect), `lightbox`, `walk`, `comment`, `queue`, `queue-edit`, `rename`, `edit-workspace`, `remove-workspace`,
/// `hover=X,Y` and `rclick=X,Y`, `click=X,Y`, `dclick=X,Y`, `drag=X,Y,X2,Y2` (held), `drop=X,Y,X2,Y2` (window points, as the snapshot's pixels).
fn settled(shell: &mut Shell, stage: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let open = shell.open_session(cx);
    let workspace = shell.workspaces.first().map(|entry| entry.info.id.clone());
    if matches!(stage, "retry" | "thinking" | "waits") {
        shell.running.extend(open.clone());
    }
    match stage {
        _ if stage.starts_with(['/', '@']) => {
            shell.set_draft(stage, None, window, cx);
            shell.mention_edited(window, cx);
        }
        "workers" => shell.stage_workers(cx),
        "docks" => shell.stage_docks(cx),
        "splash" => shell.show_splash(cx),
        "splash-out" => shell.leave_splash(cx),
        "debug" => shell.toggle_debug(cx),
        "remote" => shell.stage_remote(cx),
        "request" => stage_request(shell, window, cx),
        "lightbox" => stage_lightbox(shell, window, cx),
        "walk" => shell.stage_walk(cx),
        "comment" => shell.stage_comment(window, cx),
        "queue" | "queue-edit" => {
            if let Some(session) = open {
                shell.queue.stage(stage, &session, window, cx);
            }
        }
        _ if stage.starts_with("preview=") => {
            let (path, line) = match stage["preview=".len()..].rsplit_once('#') {
                Some((path, line)) => (path, line.parse().ok()),
                None => (&stage["preview=".len()..], None),
            };
            shell.preview_file(path.into(), line, window, cx);
        }
        _ if stage.starts_with("provider=") => {
            shell.open_settings(crate::settings::Section::Providers, window, cx);
            shell.fold_provider_row(stage["provider=".len()..].to_string(), window, cx);
        }
        _ if stage.starts_with("key=") => {
            if let Ok(keys) =
                gpui_kit::Keystroke::parse_with_os(&stage["key=".len()..], gpui_kit::OperatingSystem::Windows)
            {
                // Through the window, after the shell's update, as a real press arrives.
                window.defer(cx, move |window, cx| {
                    window.dispatch_keystroke(keys, cx);
                });
            }
        }
        _ if stage.starts_with("type=") => {
            for letter in stage["type=".len()..].chars() {
                let keys = gpui_kit::Keystroke {
                    key: letter.to_string(),
                    key_char: Some(letter.to_string()),
                    ..Default::default()
                };
                window.defer(cx, move |window, cx| {
                    window.dispatch_keystroke(keys, cx);
                });
            }
        }
        _ if stage.starts_with("search=") => {
            shell.toggle_search(window, cx);
            shell.stage_search(&stage["search=".len()..], window, cx);
        }
        _ if stage.starts_with("find=") => {
            let words = &stage["find=".len()..];
            let (words, back) = words.split_once(',').unwrap_or((words, "0"));
            shell.stage_find(words, back.parse().unwrap_or_default(), window, cx);
        }
        "archive" => shell.open_archive(window, cx),
        "manage-models" => shell.open_models(window, cx),
        "settings" => shell.open_settings(crate::settings::Section::General, window, cx),
        _ if stage.starts_with("section=") => {
            let at = stage["section=".len()..].parse().unwrap_or_default();
            if let Some(section) = crate::settings::Section::nth(at) {
                shell.open_settings(section, window, cx);
            }
        }
        "update" => shell.stage_update(cx),
        "usage" => shell.open_settings(crate::settings::Section::Usage, window, cx),
        "model-details" => {
            shell.open_models(window, cx);
            let offered = crate::choice::offered(&shell.providers, &shell.prefs);
            if let Some(first) = offered.iter().find(|offered| offered.item.label.contains("Opus")) {
                shell.open_model_details(&first.item.id, cx);
            }
        }
        "dividers" => shell.stage_dividers(cx),
        "dictate-failed" => shell.stage_dictation_failure(cx),
        _ if stage.starts_with("dictate=") => {
            let wav = std::fs::read(&stage["dictate=".len()..]).unwrap_or_default();
            let (samples, _) = wav.get(44..).unwrap_or_default().as_chunks();
            let samples: Vec<i16> = samples.iter().map(|pair| i16::from_le_bytes(*pair)).collect();
            shell.stage_dictation(&samples, window, cx);
        }
        "aside" => {
            if let Some(open) = open.clone() {
                shell.stage_aside(open, cx);
            }
        }
        "reasoning" => shell
            .transcript
            .update(cx, |transcript, cx| transcript.set_reasoning(true, cx)),
        "retry" => shell.transcript.update(cx, |transcript, cx| transcript.stage_retry(cx)),
        "thinking" | "waits" => {
            let waits = (stage == "waits").then(|| "Waiting on 2 workers, 1 command".to_string());
            shell
                .transcript
                .update(cx, |transcript, cx| transcript.stage_thinking(waits, cx));
        }
        "shell" => shell.transcript.update(cx, |transcript, cx| transcript.stage_shell(cx)),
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

/// A finger drawn from one place to another and lifted.
fn swipe(from: Point<Pixels>, to: Point<Pixels>, window: &mut Window, cx: &mut App) {
    const STEPS: u8 = 8;
    let mut touch = |phase, position| {
        let event = TouchEvent {
            id: TouchId(1),
            phase,
            position,
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::Touch(event), cx);
    };
    touch(TouchPhase::Started, from);
    for step in 1..=STEPS {
        touch(
            TouchPhase::Moved,
            from + (to - from) * (f32::from(step) / f32::from(STEPS)),
        );
    }
    touch(TouchPhase::Ended, to);
}

/// `scroll=X,Y,DY` scrolls what is there down by DY, `pan=` to the right, `swipe=X,Y,X,Y` draws a finger from one point to the other, `wheel=X,Y,LINES` as a wheel does, `shift-wheel=` with shift held; `mclick=X,Y` clicks the middle button; `hover=X,Y` rests the pointer there; `click=X,Y` also clicks, `dclick=` twice; `press=X,Y` presses and stays down, `held=X,Y` moves on so; `rclick=X,Y` right-clicks, opening a context menu; `drag=` presses at
/// the first point and moves to the second, `drop=` also lets go there.
fn pointer(stage: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let Some((what, at)) = stage.split_once('=') else {
        return;
    };
    let numbers: Vec<f32> = at.split(',').filter_map(|number| number.parse().ok()).collect();
    let [x, y, rest @ ..] = numbers.as_slice() else {
        return;
    };
    let position = point(px(*x), px(*y));
    let to = match rest {
        [x, y] => Some(point(px(*x), px(*y))),
        _ => None,
    };
    let down = match rest {
        [dy] => *dy,
        _ => 0.,
    };
    let what = what.to_string();
    // After the shell's update, so a listener the pointer reaches can update it.
    window.defer(cx, move |window, cx| {
        let pressed = (what == "held").then_some(MouseButton::Left);
        move_to(position, pressed, window, cx);
        match (what.as_str(), to) {
            ("rclick", _) => {
                press(MouseButton::Right, position, 1, window, cx);
                release(MouseButton::Right, position, 1, window, cx);
            }
            ("click" | "dclick", _) => {
                let count = if what == "dclick" { 2 } else { 1 };
                press(MouseButton::Left, position, count, window, cx);
                release(MouseButton::Left, position, count, window, cx);
            }
            ("press", _) => press(MouseButton::Left, position, 1, window, cx),
            ("mclick", _) => {
                press(MouseButton::Middle, position, 1, window, cx);
                release(MouseButton::Middle, position, 1, window, cx);
            }
            ("swipe", Some(to)) => swipe(position, to, window, cx),
            ("wheel" | "shift-wheel", _) => {
                let lines = match what.as_str() {
                    "wheel" => point(0., -down),
                    _ => point(-down, 0.),
                };
                let event = ScrollEvent {
                    position,
                    delta: ScrollDelta::Lines(lines),
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::Scroll(event), cx);
            }
            ("scroll" | "pan", _) => {
                let across = what == "pan";
                let delta = if across {
                    point(px(-down), px(0.))
                } else {
                    point(px(0.), px(-down))
                };
                let event = ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(delta),
                    // A hidden window draws too few frames for the wheel to glide.
                    source: ScrollSource::Touch,
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::Scroll(event), cx);
            }
            ("drag" | "drop", Some(to)) => {
                press(MouseButton::Left, position, 1, window, cx);
                move_to((position + to) / 2., Some(MouseButton::Left), window, cx);
                move_to(to, Some(MouseButton::Left), window, cx);
                if what == "drop" {
                    release(MouseButton::Left, to, 1, window, cx);
                }
            }
            _ => {}
        }
    });
}

fn move_to(position: Point<Pixels>, pressed_button: Option<MouseButton>, window: &mut Window, cx: &mut App) {
    let event = MouseMoveEvent {
        position,
        pressed_button,
        modifiers: Default::default(),
    };
    window.dispatch_event(PlatformInput::MouseMove(event), cx);
}

fn press(button: MouseButton, position: Point<Pixels>, click_count: usize, window: &mut Window, cx: &mut App) {
    let down = MouseDownEvent {
        button,
        position,
        modifiers: Default::default(),
        click_count,
        first_mouse: false,
    };
    window.dispatch_event(PlatformInput::MouseDown(down), cx);
}

fn release(button: MouseButton, position: Point<Pixels>, click_count: usize, window: &mut Window, cx: &mut App) {
    let up = MouseUpEvent {
        button,
        position,
        modifiers: Default::default(),
        click_count,
    };
    window.dispatch_event(PlatformInput::MouseUp(up), cx);
}

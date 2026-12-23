//! Notifications: which alerts reach the desktop, and the sound each plays.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, PathPromptOptions,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, svg,
};

use super::rows::{self, Dropdown};
use crate::alerts::Kind;
use crate::app::Shell;
use crate::design::{color, control};
use crate::i18n::{find, t};
use crate::sound;

const SILENT: &str = "none";

fn said(key: &str) -> SharedString {
    find(key).map_or_else(|| key.to_string().into(), Into::into)
}

/// The title and description of a kind's row in `block`.
fn copy(block: &str, kind: Kind) -> (SharedString, SharedString) {
    let key = format!("settings.general.{block}.{}", kind.key());
    (said(&format!("{key}.title")), said(&format!("{key}.description")))
}

/// Copies `from` into `folder` as the user's own sound, saying under which name it is kept.
fn keep(from: &PathBuf, folder: PathBuf) -> Result<String, String> {
    if sound::mime(from).is_none() {
        return Err(t("drift.settings.sound.audioFileRequired").into());
    }
    let size = std::fs::metadata(from).map_err(|error| error.to_string())?.len();
    if size > sound::MAX_BYTES {
        return Err(t("drift.settings.sound.maxSize").into());
    }
    let name = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::copy(from, folder.join(&name)))
        .map_err(|error| error.to_string())?;
    Ok(name)
}

impl Shell {
    fn pick_sound(&mut self, kind: Kind, id: &str, cx: &mut Context<Self>) {
        let sound = (id != SILENT).then(|| id.to_string());
        self.prefs.update(|prefs| prefs.alerts.of_mut(kind).sound = sound);
        self.play_sound(id, cx);
        cx.notify();
    }

    /// Asks for a sound file, keeps a copy of it, and has `kind` play it.
    fn choose_sound(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let folder = self.prefs.sounds();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let kept = cx.background_executor().spawn(async move { keep(&path, folder) }).await;
            this.update(cx, |shell, cx| {
                let error = match kept {
                    Ok(name) => {
                        shell.prefs.update(|prefs| prefs.alerts.custom = Some(name));
                        shell.pick_sound(kind, sound::CUSTOM, cx);
                        None
                    }
                    Err(error) => Some(error),
                };
                if let Some(settings) = shell.settings() {
                    settings.error = error;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

pub fn render(shell: &Shell, error: Option<&String>, cx: &mut Context<Shell>) -> AnyElement {
    let alerts = &shell.prefs.alerts;
    let desktop: Vec<_> = Kind::ALL
        .into_iter()
        .map(|kind| {
            rows::switch(
                &format!("notify-{}", kind.key()),
                copy("notifications", kind),
                Some(alerts.of(kind).notify),
                Rc::new(move |shell, cx| {
                    shell.prefs.update(|prefs| {
                        let alert = prefs.alerts.of_mut(kind);
                        alert.notify = !alert.notify;
                    });
                    cx.notify();
                }),
                cx,
            )
        })
        .collect();
    let sounds: Vec<_> = Kind::ALL.into_iter().map(|kind| sound_row(shell, kind, cx)).collect();
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(rows::group(t("settings.general.section.notifications"), desktop))
        .child(rows::group(t("settings.general.section.sounds"), sounds))
        .children(error.map(|error| {
            div()
                .text_size(px(12.))
                .text_color(color::danger())
                .child(error.clone())
        }))
        .into_any_element()
}

/// Silence, then the shipped sounds under their groups, then the user's own.
fn options(own: Option<&String>) -> Vec<(SharedString, SharedString)> {
    let mut options = vec![(SILENT.into(), t("sound.option.none").into())];
    for (group, name, count) in sound::GROUPS {
        options.push((SharedString::default(), said(group)));
        options.extend((1..=count).map(|index| {
            let id = sound::id(name, index);
            let label = said(&format!("sound.option.{}", id.replace('-', "")));
            (id.into(), label)
        }));
    }
    options.extend(own.map(|name| {
        let label = format!("{}: {name}", t("prompt.slash.badge.custom"));
        (sound::CUSTOM.into(), label.into())
    }));
    options
}

fn sound_row(shell: &Shell, kind: Kind, cx: &mut Context<Shell>) -> AnyElement {
    let alerts = &shell.prefs.alerts;
    let chosen = alerts.of(kind).sound.clone().unwrap_or_else(|| SILENT.into());
    let picker = rows::dropdown(
        &format!("sound-{}", kind.key()),
        Dropdown {
            options: options(alerts.custom.as_ref()),
            selected: vec![chosen.into()],
            label: None,
        },
        Rc::new(move |shell, id, cx| shell.pick_sound(kind, id, cx)),
        cx,
    );
    let own = div()
        .id(SharedString::from(format!("sound-own-{}", kind.key())))
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(px(6.))
        .border_1()
        .border_color(color::edge())
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .child(
            svg()
                .path("icons/plus.svg")
                .size(px(14.))
                .text_color(color::ink_muted()),
        )
        .on_click(cx.listener(move |shell, _, _, cx| shell.choose_sound(kind, cx)));
    let (title, description) = copy("sounds", kind);
    rows::row(format!("sound-row-{}", kind.key()), title, description)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(picker)
                .child(control::hinted(own, t("drift.settings.sound.chooseCustom"))),
        )
        .into_any_element()
}

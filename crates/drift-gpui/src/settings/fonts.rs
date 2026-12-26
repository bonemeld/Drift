//! Picking a font: the installed ones, each in its own face, after the default; a box to type its name in where they
//! cannot be listed.

use std::rc::Rc;
use std::sync::OnceLock;

use gpui_kit::{AnyElement, AppContext as _, Context, Entity, IntoElement as _, SharedString, Window};

use super::fields::{self, Save};
use super::rows;
use crate::app::Shell;
use crate::i18n::t_with;
use crate::picker::{Item, Picker, PickerEvent};

/// An installed font family, and whether its regular face is monospaced.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Font {
    pub family: String,
    pub monospaced: bool,
}

static INSTALLED: OnceLock<Vec<Font>> = OnceLock::new();

/// Lists the installed fonts, once, away from the window's own thread.
pub fn read(cx: &mut Context<Shell>) {
    if INSTALLED.get().is_some() {
        return;
    }
    let listed = cx.background_spawn(async { INSTALLED.set(crate::host::fonts()).ok() });
    cx.spawn(async move |this, cx| {
        listed.await;
        this.update(cx, |_, cx| cx.notify()).ok();
    })
    .detach();
}

struct Chosen {
    picker: Entity<Picker>,
    save: Save,
}

/// What a font is for: the one used when none is chosen, and whether only fonts for code will do.
#[derive(Clone)]
pub struct Use {
    pub default: SharedString,
    pub code: bool,
}

/// The control naming the font `now`, empty for the default.
pub fn pick(
    id: &'static str,
    (now, kind): (&str, Use),
    save: Save,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let fits = |font: &&Font| font.monospaced || !kind.code;
    let listed: Vec<&Font> = INSTALLED.get().into_iter().flatten().filter(fits).collect();
    if listed.is_empty() {
        let look = fields::Look {
            width: Some(rows::PICKER_WIDTH),
            placeholder: kind.default,
            ..fields::Look::default()
        };
        return fields::saved(id, (now, look), save, window, cx);
    }
    let default = t_with("drift.font.defaultNamed", &[("font", &kind.default)]);
    let first = Item {
        label: default.clone(),
        face: Some(kind.default),
        ..Item::default()
    };
    let fonts = listed.into_iter().map(|font| Item {
        id: font.family.clone(),
        label: font.family.clone(),
        face: Some(font.family.clone().into()),
        ..Item::default()
    });
    let items = std::iter::once(first).chain(fonts).collect();
    let shell = cx.weak_entity();
    let chosen = window.use_keyed_state(id, cx, |window, cx| {
        let picker = cx.new(|cx| Picker::new(id, "common.search.placeholder", window, cx).boxed(rows::PICKER_WIDTH));
        cx.subscribe(&picker, move |chosen: &mut Chosen, _, event: &PickerEvent, cx| {
            if let PickerEvent::Picked(font) = event {
                let (save, font) = (Rc::clone(&chosen.save), font.clone());
                shell.update(cx, |shell, cx| save(shell, font, cx)).ok();
            }
        })
        .detach();
        Chosen {
            picker,
            save: Rc::clone(&save),
        }
    });
    let picker = chosen.update(cx, |chosen, _| {
        chosen.save = save;
        chosen.picker.clone()
    });
    let fallback = if now.is_empty() { default } else { now.to_string() };
    picker.update(cx, |picker, cx| picker.set(items, Some(now.to_string()), fallback, cx));
    picker.into_any_element()
}

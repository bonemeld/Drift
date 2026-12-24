//! Appearance's rows for the splash, and for how the mascot swims.

use std::rc::Rc;

use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, Window};

use super::{fields, rows};
use crate::app::Shell;
use crate::design::type_;
use crate::i18n::{find, t};
use crate::mascot::Swim;
use crate::prefs::Prefs;
use crate::splash::{Exit, Splash};

const SWIMS: [(&str, Swim); 4] = [
    ("bounce", Swim::Bounce),
    ("float", Swim::Float),
    ("pulse", Swim::Pulse),
    ("still", Swim::Still),
];
const EXITS: [(&str, Exit); 3] = [("wave", Exit::Wave), ("fade", Exit::Fade), ("lift", Exit::Lift)];
const LONGEST: [(&str, u64); 3] = [("brief", 1500), ("balanced", 3200), ("extended", 5000)];

/// A row that picks one of `options`.
fn choice<T: Copy + PartialEq + 'static>(
    row: &'static str,
    options: &'static [(&'static str, T)],
    now: T,
    set: fn(&mut Splash, T),
    cx: &mut Context<Shell>,
) -> AnyElement {
    let said = |key: String| find(&format!("startup.settings.{row}.{key}")).unwrap_or_default();
    let labels = options
        .iter()
        .map(|(key, _)| ((*key).into(), said((*key).to_string()).into()))
        .collect();
    let chosen = options.iter().find(|(_, option)| *option == now);
    let pick: rows::Pick = Rc::new(move |shell, key, cx| {
        if let Some((_, option)) = options.iter().find(|(known, _)| *known == key) {
            change(shell, |splash| set(splash, *option), cx);
        }
    });
    let id = format!("splash-{row}");
    let buttons = rows::segmented(&id, labels, chosen.map_or("", |(key, _)| key), pick, cx);
    rows::row(id, said("title".into()), said("description".into()))
        .child(buttons)
        .into_any_element()
}

fn change(shell: &mut Shell, change: impl FnOnce(&mut Splash), cx: &mut Context<Shell>) {
    shell.prefs.update(|prefs: &mut Prefs| change(&mut prefs.splash));
    cx.notify();
}

pub fn render(splash: &Splash, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let shown = rows::switch(
        "splash-show",
        (
            t("startup.settings.show.title").into(),
            t("startup.settings.show.description").into(),
        ),
        Some(splash.on),
        Rc::new(|shell, cx| change(shell, |splash| splash.on = !splash.on, cx)),
        cx,
    );
    let mut lines = vec![
        shown,
        choice("mascot", &SWIMS, splash.mascot, |splash, swim| splash.mascot = swim, cx),
    ];
    if splash.on {
        lines.push(choice(
            "exit",
            &EXITS,
            splash.exit,
            |splash, exit| splash.exit = exit,
            cx,
        ));
        lines.push(choice(
            "duration",
            &LONGEST,
            splash.longest,
            |splash, longest| splash.longest = longest,
            cx,
        ));
        let look = fields::Look {
            width: Some(208.),
            placeholder: type_::ui_font(),
            ..fields::Look::default()
        };
        let save: fields::Save = Rc::new(|shell, font, cx| change(shell, |splash| splash.font = font, cx));
        let font = fields::saved("splash-font", (&splash.font, look), save, window, cx);
        let row = rows::row(
            "splash-font-row",
            t("startup.settings.font.title"),
            t("startup.settings.font.description"),
        );
        lines.push(row.child(font).into_any_element());
    }
    rows::group(t("startup.settings.title"), lines)
}

//! Colour: the bases a theme is built on, as `src/styles/app.css` names them, and the one in use now. Views ask for
//! a token by name and never hold a colour of their own, so a theme change repaints everything.

use std::cell::Cell;

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, rgb, rgba};
use serde::{Deserialize, Serialize};

use super::{px, type_};

#[derive(Clone, Copy)]
pub struct Tokens {
    pub bg: u32,
    pub surface: u32,
    /// The sidebar's own colour; most bases give it the surface's.
    pub sidebar: u32,
    pub raised: u32,
    pub overlay: u32,
    pub edge: u32,
    pub edge_strong: u32,
    pub ink: u32,
    pub ink_muted: u32,
    pub ink_faint: u32,
    pub accent: u32,
    pub accent_ink: u32,
    pub ok: u32,
    pub warn: u32,
    pub danger: u32,
    pub dark: bool,
}

pub struct Base {
    pub id: &'static str,
    pub tokens: Tokens,
}

const fn dark(surfaces: [u32; 6], inks: [u32; 3], accent: u32) -> Tokens {
    let [bg, surface, raised, overlay, edge, edge_strong] = surfaces;
    let [ink, ink_muted, ink_faint] = inks;
    Tokens {
        bg,
        surface,
        sidebar: surface,
        raised,
        overlay,
        edge,
        edge_strong,
        ink,
        ink_muted,
        ink_faint,
        accent,
        accent_ink: 0x111111,
        ok: 0x7ccf8e,
        warn: 0xe8c170,
        danger: 0xf07e7e,
        dark: true,
    }
}

const fn light(surfaces: [u32; 6], inks: [u32; 3], accent: u32) -> Tokens {
    Tokens {
        accent_ink: 0xffffff,
        ok: 0x24804a,
        warn: 0x956b0c,
        danger: 0xc93a3a,
        dark: false,
        ..dark(surfaces, inks, accent)
    }
}

const CHARCOAL: Tokens = dark(
    [0x181818, 0x1f1f1f, 0x282828, 0x2e2e2e, 0x303030, 0x454545],
    [0xececec, 0xababab, 0x7d7d7d],
    0xf3a25f,
);

/// Every base, the default first.
pub const BASES: [Base; 10] = [
    Base {
        id: "drift-charcoal",
        tokens: CHARCOAL,
    },
    Base {
        id: "drift-claude",
        tokens: Tokens {
            sidebar: 0x121211,
            ..dark(
                [0x171715, 0x201f1d, 0x292826, 0x2b2a28, 0x2e2d2a, 0x43413d],
                [0xf5f4ef, 0xc2c0b6, 0x8f8d85],
                0xd97757,
            )
        },
    },
    Base {
        id: "drift-black",
        tokens: dark(
            [0x000000, 0x0c0c0c, 0x171717, 0x1c1c1c, 0x242424, 0x383838],
            [0xededed, 0xa8a8a8, 0x787878],
            0x7aa2f7,
        ),
    },
    Base {
        id: "drift-dim",
        tokens: dark(
            [0x22252a, 0x282b31, 0x31353c, 0x363a42, 0x3b3f47, 0x50555f],
            [0xe8eaed, 0xadb2ba, 0x838891],
            0x7aa2f7,
        ),
    },
    Base {
        id: "drift-mocha",
        tokens: dark(
            [0x1b1714, 0x221d1a, 0x2b2521, 0x312a25, 0x382f2a, 0x4e433b],
            [0xeee6dd, 0xb8ab9e, 0x8b7e72],
            0xdf8a63,
        ),
    },
    Base {
        id: "drift-midnight",
        tokens: dark(
            [0x0e1218, 0x131922, 0x1a212c, 0x1f2733, 0x242d3a, 0x364256],
            [0xe3e9f1, 0xa1adbd, 0x737f91],
            0x7aa2f7,
        ),
    },
    Base {
        id: "drift-forest",
        tokens: dark(
            [0x111613, 0x161c18, 0x1d2520, 0x222b25, 0x27312b, 0x39473e],
            [0xe2eae4, 0xa3b1a7, 0x75857a],
            0x7ccf8e,
        ),
    },
    Base {
        id: "drift-plum",
        tokens: Tokens {
            accent_ink: 0x1d1120,
            ok: 0x83c896,
            warn: 0xdfb46e,
            danger: 0xe47e8a,
            ..dark(
                [0x171119, 0x211824, 0x2d2031, 0x35263a, 0x3d2b43, 0x553a5e],
                [0xeee5f0, 0xb09db4, 0x725e76],
                0xd29ad8,
            )
        },
    },
    Base {
        id: "drift-light",
        tokens: light(
            [0xf6f6f6, 0xfbfbfb, 0xffffff, 0xffffff, 0xe3e3e3, 0xc9c9c9],
            [0x1b1b1b, 0x575757, 0x7d7d7d],
            0x2563d9,
        ),
    },
    Base {
        id: "drift-paper",
        tokens: light(
            [0xf4f1e9, 0xf9f7f1, 0xfffdf9, 0xffffff, 0xe4ded2, 0xcbc2b2],
            [0x2a2620, 0x605950, 0x857c70],
            0xb9572f,
        ),
    },
];

/// The base of the user's own colours.
pub const CUSTOM: &str = "drift-custom";
/// A background brighter than this is a light one.
const LIGHT: f32 = 0.6;

/// The user's own colours, each `#rrggbb`; the rest of a base is mixed from them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Custom {
    pub background: String,
    pub surface: String,
    pub text: String,
    pub accent: String,
}

impl Default for Custom {
    fn default() -> Self {
        Self {
            background: "#161616".into(),
            surface: "#1e1e1e".into(),
            text: "#ececec".into(),
            accent: "#a78bfa".into(),
        }
    }
}

/// A `#rrggbb` colour.
pub fn hex(written: &str) -> Option<u32> {
    let digits = written.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    u32::from_str_radix(digits, 16).ok()
}

fn channels(hex: u32) -> [f32; 3] {
    [hex >> 16, hex >> 8, hex].map(|channel| (channel & 0xff) as f32)
}

/// How light a colour reads, 0 to 1.
fn brightness(hex: u32) -> f32 {
    let [red, green, blue] = channels(hex);
    (red * 0.299 + green * 0.587 + blue * 0.114) / 255.
}

/// `share` of `of`, the rest `into`.
fn mix(of: u32, share: f32, into: u32) -> u32 {
    let (of, into) = (channels(of), channels(into));
    of.iter().zip(into).fold(0, |mixed, (of, into)| {
        (mixed << 8) | (of * share + into * (1. - share)).round() as u32
    })
}

/// What reads on `accent`.
fn ink_on(accent: u32) -> u32 {
    if brightness(accent) > 0.55 { 0x111111 } else { 0xffffff }
}

impl Custom {
    fn tokens(&self) -> Tokens {
        let kept = Self::default();
        let read = |own: &str, kept: &str| hex(own).or_else(|| hex(kept)).unwrap_or_default();
        let bg = read(&self.background, &kept.background);
        let surface = read(&self.surface, &kept.surface);
        let ink = read(&self.text, &kept.text);
        let accent = read(&self.accent, &kept.accent);
        let inks = [ink, mix(ink, 0.7, bg), mix(ink, 0.5, bg)];
        let toward = |shares: [f32; 4], end: u32| {
            let [raised, overlay, edge, edge_strong] = shares.map(|share| mix(surface, share, end));
            [bg, surface, raised, overlay, edge, edge_strong]
        };
        let tokens = match brightness(bg) > LIGHT {
            true => light(toward([0.94, 0.97, 0.88, 0.76], 0), inks, accent),
            false => dark(toward([0.94, 0.9, 0.88, 0.76], 0xffffff), inks, accent),
        };
        Tokens {
            accent_ink: ink_on(accent),
            ..tokens
        }
    }
}

/// The colours the custom base has from now on; the window follows at the next [`apply`].
pub fn set_custom(custom: &Custom) {
    OWN.with(|own| own.set(Some(custom.tokens())));
}

/// Every base to choose from, the user's own last.
pub fn bases() -> impl Iterator<Item = (&'static str, Tokens)> {
    BASES
        .iter()
        .map(|base| (base.id, base.tokens))
        .chain([(CUSTOM, base(CUSTOM))])
}

thread_local! {
    static OWN: Cell<Option<Tokens>> = const { Cell::new(None) };
    /// The theme in use. Views are drawn on one thread, so a token is read without passing a context around.
    static NOW: Cell<Tokens> = const { Cell::new(CHARCOAL) };
}

fn now() -> Tokens {
    NOW.with(Cell::get)
}

pub fn is_dark() -> bool {
    now().dark
}

fn solid(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// `hex` at `alpha` of 255.
fn veiled(hex: u32, alpha: u32) -> Hsla {
    rgba((hex << 8) | alpha).into()
}

pub fn bg() -> Hsla {
    solid(now().bg)
}
pub fn surface() -> Hsla {
    solid(now().surface)
}
pub fn sidebar() -> Hsla {
    solid(now().sidebar)
}
pub fn raised() -> Hsla {
    solid(now().raised)
}
pub fn overlay() -> Hsla {
    solid(now().overlay)
}
/// What a control to type or pick in is filled with: darker than the panel it is let into.
pub fn field() -> Hsla {
    veiled(now().bg, 0xb3)
}
pub fn edge() -> Hsla {
    solid(now().edge)
}
pub fn edge_soft() -> Hsla {
    veiled(now().edge, 0xa6)
}
pub fn edge_strong() -> Hsla {
    solid(now().edge_strong)
}
pub fn ink() -> Hsla {
    solid(now().ink)
}
pub fn ink_muted() -> Hsla {
    solid(now().ink_muted)
}
pub fn ink_faint() -> Hsla {
    solid(now().ink_faint)
}
pub fn accent() -> Hsla {
    solid(now().accent)
}
/// Behind the words a search found; the one its cursor is on stands out.
pub fn mark(active: bool) -> Hsla {
    accent().opacity(if active { 0.6 } else { 0.25 })
}
pub fn accent_ink() -> Hsla {
    solid(now().accent_ink)
}
pub fn ok() -> Hsla {
    solid(now().ok)
}
pub fn warn() -> Hsla {
    solid(now().warn)
}
pub fn danger() -> Hsla {
    solid(now().danger)
}
/// What is chosen or open, on whatever it lies: a veil of the text's colour, so it shows on every surface.
pub fn selected() -> Hsla {
    veiled(now().ink, 0x1a)
}
/// What the pointer is on, a thinner veil than what is chosen.
pub fn hover() -> Hsla {
    veiled(now().ink, 0x10)
}
/// A row under the pointer: one already chosen keeps its look.
pub fn hovered(chosen: bool) -> Hsla {
    if chosen { selected() } else { hover() }
}
/// The panels a page of settings is made of.
pub fn card() -> Hsla {
    veiled(now().raised, 0x8c)
}

/// The named accents, each with its shade for dark bases and for light ones.
pub const ACCENTS: [(&str, u32, u32); 10] = [
    ("blue", 0x7aa2f7, 0x2563d9),
    ("violet", 0xa78bfa, 0x6d47d9),
    ("pink", 0xec8fc6, 0xc2367f),
    ("red", 0xf2797c, 0xc93a3a),
    ("orange", 0xf3a25f, 0xc45c17),
    ("amber", 0xe8c170, 0x956b0c),
    ("green", 0x7ccf8e, 0x24804a),
    ("teal", 0x5ec7c2, 0x1b7f7a),
    ("clay", 0xdf8a63, 0xb9572f),
    ("silver", 0xcfcfcf, 0x3f3f3f),
];

/// The base `base` names, an unknown one the default.
pub fn base(base: &str) -> Tokens {
    if base == CUSTOM {
        return OWN.with(Cell::get).unwrap_or_else(|| Custom::default().tokens());
    }
    BASES
        .iter()
        .find(|known| known.id == base)
        .map_or(CHARCOAL, |known| known.tokens)
}

/// `accent`'s shade for a base, or the base's own: a named accent, or `#rrggbb` of the user's own.
pub fn accent_for(tokens: &Tokens, accent: Option<&str>) -> u32 {
    let accent = accent.unwrap_or_default();
    if let Some(&(_, dark, light)) = ACCENTS.iter().find(|(name, ..)| *name == accent) {
        return if tokens.dark { dark } else { light };
    }
    hex(accent).unwrap_or(tokens.accent)
}

/// The accent in use, in its shade for a light or a dark surface that is not the app's own.
pub fn accent_on(light_surface: bool) -> u32 {
    let accent = now().accent;
    let pair = ACCENTS
        .iter()
        .find(|(_, dark, light)| [*dark, *light].contains(&accent));
    pair.map_or(accent, |(_, dark, light)| if light_surface { *light } else { *dark })
}

/// Makes `base` the theme in `accent`, an unknown name the default, and sets the kit's own widgets to match.
pub fn apply(base_id: &str, chosen: Option<&str>, cx: &mut App) {
    let mut tokens = base(base_id);
    tokens.accent = accent_for(&tokens, chosen);
    if chosen.and_then(hex).is_some() {
        tokens.accent_ink = ink_on(tokens.accent);
    }
    NOW.with(|now| now.set(tokens));

    let mode = if tokens.dark { ThemeMode::Dark } else { ThemeMode::Light };
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = type_::ui_font();
        theme.mono_font_family = type_::code_font();
        theme.font_size = px(16.);
        theme.mono_font_size = px(type_::code().size());
        theme.highlight_theme = type_::code().syntax.theme(tokens.dark, &theme.highlight_theme);
        let colors = &mut theme.colors;
        colors.background = bg();
        colors.foreground = ink();
        colors.border = edge();
        colors.input = edge_strong();
        colors.muted = raised();
        colors.muted_foreground = ink_muted();
        colors.accent = selected();
        colors.button_hover = hover();
        colors.button_active = selected();
        colors.secondary_hover = hover();
        colors.list_hover = hover();
        colors.list_active = selected();
        colors.accent_foreground = ink();
        colors.primary = accent();
        colors.primary_foreground = solid(tokens.accent_ink);
        colors.link = accent();
        colors.link_hover = accent();
        colors.link_active = accent();
        colors.caret = ink();
        colors.slider_bar = accent();
        colors.slider_thumb = ink();
        colors.tab_bar = field();
        colors.tab_bar_segmented = field();
        colors.tab_active = raised();
        colors.tab_active_foreground = ink();
        colors.tab_foreground = ink_muted();
        colors.selection = veiled(tokens.accent, 0x40);
        colors.ring = edge_strong();
        colors.popover = solid(tokens.overlay);
        colors.popover_foreground = ink();
        colors.scrollbar = veiled(0, 0);
        colors.scrollbar_thumb = veiled(tokens.ink, 0x26);
        colors.scrollbar_thumb_hover = veiled(tokens.ink, 0x40);
        colors.table = bg();
        colors.table_even = bg();
        colors.table_hover = raised();
        colors.table_row_border = edge();
        colors.table_head = surface();
        colors.table_head_foreground = ink();
    });
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_of_the_users_own_is_mixed_from_three_colours() {
        let own = |background: &str, surface: &str, text: &str| {
            Custom {
                background: background.into(),
                surface: surface.into(),
                text: text.into(),
                accent: "#ffee00".into(),
            }
            .tokens()
        };
        let night = own("#000000", "#202020", "#ffffff");
        assert!(night.dark && night.raised > night.surface && night.edge_strong > night.edge);
        assert_eq!((night.ink_faint, night.accent_ink), (0x808080, 0x111111));
        let paper = own("#ffffff", "#f0f0f0", "#000000");
        assert!(!paper.dark && paper.raised < paper.surface);
        assert_eq!(own("red", "#202020", "#ffffff").bg, 0x161616);
    }
}

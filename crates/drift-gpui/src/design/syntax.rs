//! The colours code is highlighted in: the palettes 2.6 offers, each with a dark side, a light side or both.

use std::sync::Arc;

use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::{Hsla, rgb};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{color, type_};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Syntax {
    #[default]
    Automatic,
    Github,
    Vitesse,
    One,
    Dracula,
    Nord,
}

impl Syntax {
    pub const ALL: [(Self, &str); 6] = [
        (Self::Automatic, "automatic"),
        (Self::Github, "github"),
        (Self::Vitesse, "vitesse"),
        (Self::One, "one"),
        (Self::Dracula, "dracula"),
        (Self::Nord, "nord"),
    ];

    fn palette(self, dark: bool) -> &'static Palette {
        match (self, dark) {
            (Self::Automatic | Self::Github, true) => &GITHUB_DARK,
            (Self::Automatic | Self::Github, false) => &GITHUB_LIGHT,
            (Self::Vitesse, true) => &VITESSE_DARK,
            (Self::Vitesse, false) => &VITESSE_LIGHT,
            (Self::One, true) => &ONE_DARK,
            (Self::One, false) => &ONE_LIGHT,
            (Self::Dracula, _) => &DRACULA,
            (Self::Nord, _) => &NORD,
        }
    }

    /// This palette over `base`, the kit's own theme, which keeps everything but the code's colours.
    pub fn theme(self, dark: bool, base: &HighlightTheme) -> Arc<HighlightTheme> {
        let mut theme = base.clone();
        if let Ok(syntax) = serde_json::from_value(self.palette(dark).styles()) {
            theme.style.syntax = syntax;
        }
        Arc::new(theme)
    }
}

struct Palette {
    text: &'static str,
    comment: &'static str,
    keyword: &'static str,
    string: &'static str,
    escape: &'static str,
    number: &'static str,
    constant: &'static str,
    function: &'static str,
    kind: &'static str,
    property: &'static str,
    variable: &'static str,
    tag: &'static str,
}

impl Palette {
    /// The colour of one of the theme's names for a piece of code.
    fn color(&self, name: &str) -> &'static str {
        match name {
            "attribute" | "function" | "link_uri" => self.function,
            "boolean" | "constant" | "string.special.symbol" | "variable.special" | "variant" => self.constant,
            "comment" | "comment.doc" => self.comment,
            "constructor" | "enum" | "type" => self.kind,
            "keyword" | "label" | "operator" | "preproc" | "title" => self.keyword,
            "link_text" | "string" | "text.literal" | "text.code.span" => self.string,
            "number" => self.number,
            "property" => self.property,
            "string.escape" | "string.regex" | "string.special" => self.escape,
            "tag" => self.tag,
            "variable" => self.variable,
            _ => self.text,
        }
    }

    fn styles(&self) -> serde_json::Value {
        let mut styles: serde_json::Map<_, _> = NAMES
            .iter()
            .map(|name| ((*name).to_string(), json!({ "color": self.color(name) })))
            .collect();
        styles["title"]["font_weight"] = json!(600);
        styles.insert("emphasis".into(), json!({ "font_style": "italic" }));
        styles.insert("emphasis.strong".into(), json!({ "font_weight": 700 }));
        styles.into()
    }
}

/// The colour the palette in use gives one of [`crate::highlight`]'s names.
pub fn ink(name: &str) -> Hsla {
    let palette = type_::code().syntax.palette(color::is_dark());
    color::hex(palette.color(name)).map_or_else(color::ink, |shade| rgb(shade).into())
}

const NAMES: [&str; 28] = [
    "attribute",
    "boolean",
    "comment",
    "comment.doc",
    "constant",
    "constructor",
    "embedded",
    "enum",
    "function",
    "keyword",
    "label",
    "link_text",
    "link_uri",
    "number",
    "operator",
    "preproc",
    "property",
    "string",
    "string.escape",
    "string.regex",
    "string.special",
    "string.special.symbol",
    "tag",
    "text.literal",
    "text.code.span",
    "title",
    "type",
    "variable",
];

const GITHUB_DARK: Palette = Palette {
    text: "#e6edf3",
    comment: "#8b949e",
    keyword: "#ff7b72",
    string: "#a5d6ff",
    escape: "#79c0ff",
    number: "#79c0ff",
    constant: "#79c0ff",
    function: "#d2a8ff",
    kind: "#ffa657",
    property: "#79c0ff",
    variable: "#e6edf3",
    tag: "#7ee787",
};
const GITHUB_LIGHT: Palette = Palette {
    text: "#24292e",
    comment: "#6a737d",
    keyword: "#d73a49",
    string: "#032f62",
    escape: "#22863a",
    number: "#005cc5",
    constant: "#005cc5",
    function: "#6f42c1",
    kind: "#6f42c1",
    property: "#005cc5",
    variable: "#24292e",
    tag: "#22863a",
};
const VITESSE_DARK: Palette = Palette {
    text: "#dbd7ca",
    comment: "#758575",
    keyword: "#4d9375",
    string: "#c98a7d",
    escape: "#c4704f",
    number: "#4c9a91",
    constant: "#c99076",
    function: "#80a665",
    kind: "#5da994",
    property: "#b8a965",
    variable: "#bd976a",
    tag: "#4d9375",
};
const VITESSE_LIGHT: Palette = Palette {
    text: "#393a34",
    comment: "#a0ada0",
    keyword: "#1e754f",
    string: "#b56959",
    escape: "#ab5e3f",
    number: "#2f798a",
    constant: "#a65e2b",
    function: "#59873a",
    kind: "#2e8f82",
    property: "#998418",
    variable: "#b07d48",
    tag: "#1e754f",
};
const ONE_DARK: Palette = Palette {
    text: "#abb2bf",
    comment: "#7f848e",
    keyword: "#c678dd",
    string: "#98c379",
    escape: "#56b6c2",
    number: "#d19a66",
    constant: "#d19a66",
    function: "#61afef",
    kind: "#e5c07b",
    property: "#e06c75",
    variable: "#e06c75",
    tag: "#e06c75",
};
const ONE_LIGHT: Palette = Palette {
    text: "#383a42",
    comment: "#a0a1a7",
    keyword: "#a626a4",
    string: "#50a14f",
    escape: "#0184bc",
    number: "#986801",
    constant: "#986801",
    function: "#4078f2",
    kind: "#c18401",
    property: "#e45649",
    variable: "#e45649",
    tag: "#e45649",
};
const DRACULA: Palette = Palette {
    text: "#f8f8f2",
    comment: "#6272a4",
    keyword: "#ff79c6",
    string: "#f1fa8c",
    escape: "#ff79c6",
    number: "#bd93f9",
    constant: "#bd93f9",
    function: "#50fa7b",
    kind: "#8be9fd",
    property: "#8be9fd",
    variable: "#f8f8f2",
    tag: "#ff79c6",
};
const NORD: Palette = Palette {
    text: "#d8dee9",
    comment: "#616e88",
    keyword: "#81a1c1",
    string: "#a3be8c",
    escape: "#ebcb8b",
    number: "#b48ead",
    constant: "#81a1c1",
    function: "#88c0d0",
    kind: "#8fbcbb",
    property: "#8fbcbb",
    variable: "#d8dee9",
    tag: "#81a1c1",
};

#[cfg(test)]
mod tests {
    use gpui_kit::component::highlighter::SyntaxColors;

    use super::*;

    #[test]
    fn every_palette_is_one_the_kit_can_read() {
        for (syntax, _) in Syntax::ALL {
            for dark in [true, false] {
                let read: Result<SyntaxColors, _> = serde_json::from_value(syntax.palette(dark).styles());
                assert!(read.is_ok(), "{syntax:?}: {read:?}");
            }
        }
    }
}

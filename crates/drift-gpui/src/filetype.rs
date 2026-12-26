//! A file's language icon, the way an editor shows it, as `file-icons/NAME.svg`.

use std::borrow::Cow;

use gpui_kit::{IntoElement, SharedString, Styled as _, img};

use crate::design::icon_px;

const FOLDER: &str = "file-icons/";

/// Glyphs from Seti UI (MIT, `licenses/seti-ui-LICENSE.md`), cropped to fill their tile and given brand colours.
#[derive(rust_embed::RustEmbed)]
#[folder = "../../src/assets/file-icons"]
struct Icons;

pub fn load(path: &str) -> Option<Cow<'static, [u8]>> {
    Icons::get(path.strip_prefix(FOLDER)?).map(|icon| icon.data)
}

/// The icon of the file at `path`, `size` points square.
pub fn icon(path: &str, size: f32) -> impl IntoElement {
    let path = SharedString::from(format!("{FOLDER}{}.svg", name(path)));
    img(path).size(icon_px(size)).flex_shrink_0()
}

/// The icon a file is shown with; the plain file for anything unknown.
fn name(path: &str) -> &'static str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
    if let Some(icon) = by_name(&name) {
        return icon;
    }
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => by_extension(extension),
        _ => "default",
    }
}

fn by_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "dockerfile" => "docker",
        ".gitignore" => "git_ignore",
        ".gitattributes" => "git",
        "package.json" => "npm",
        "cargo.toml" => "rust",
        "cargo.lock" | "bun.lock" | "bun.lockb" => "lock",
        "tsconfig.json" => "tsconfig",
        ".env" => "config",
        "license" => "license",
        "makefile" => "makefile",
        _ => return None,
    })
}

const EXTENSIONS: [(&str, &[&str]); 37] = [
    ("typescript", &["ts", "mts", "cts"]),
    ("react", &["tsx", "jsx"]),
    ("javascript", &["js", "mjs", "cjs"]),
    ("rust", &["rs"]),
    ("python", &["py"]),
    ("go", &["go"]),
    ("java", &["java"]),
    ("c", &["c", "h"]),
    ("cpp", &["cc", "cpp", "cxx", "hpp"]),
    ("c-sharp", &["cs"]),
    ("json", &["json", "jsonc"]),
    ("yml", &["yaml", "yml"]),
    ("config", &["toml", "ini", "cfg", "conf"]),
    ("markdown", &["md", "mdx"]),
    ("html", &["html", "htm"]),
    ("css", &["css"]),
    ("sass", &["scss", "sass"]),
    ("shell", &["sh", "bash", "zsh"]),
    ("windows", &["bat", "cmd"]),
    ("powershell", &["ps1", "psm1"]),
    ("xml", &["xml", "wit"]),
    ("svg", &["svg"]),
    ("image", &["png", "jpg", "jpeg", "gif", "webp", "ico"]),
    ("lock", &["lock"]),
    ("vue", &["vue"]),
    ("svelte", &["svelte"]),
    ("kotlin", &["kt", "kts"]),
    ("swift", &["swift"]),
    ("ruby", &["rb"]),
    ("php", &["php"]),
    ("lua", &["lua"]),
    ("db", &["sql", "db"]),
    ("zig", &["zig"]),
    ("wasm", &["wasm"]),
    ("pdf", &["pdf"]),
    ("zip", &["zip"]),
    ("csv", &["csv"]),
];

fn by_extension(extension: &str) -> &'static str {
    let known = EXTENSIONS
        .iter()
        .find(|(_, extensions)| extensions.contains(&extension));
    known.map_or("default", |(icon, _)| icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_whole_name_then_by_its_extension() {
        let named = [
            "src/main.rs",
            "a\\Cargo.toml",
            ".gitignore",
            "notes",
            ".rs",
            "x.unknown",
        ]
        .map(name);
        assert_eq!(named, ["rust", "rust", "git_ignore", "default", "default", "default"]);
    }

    #[test]
    fn every_icon_named_is_there() {
        for (icon, _) in EXTENSIONS {
            assert!(load(&format!("{FOLDER}{icon}.svg")).is_some(), "{icon}");
        }
        assert!(load("file-icons/default.svg").is_some());
    }
}

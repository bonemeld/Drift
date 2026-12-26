//! The kit's icons, the file icons, and each provider's mark as `providers/<id>.svg`, cut from the web app's sprite.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

const PROVIDER_ICONS: &str = include_str!("../../../public/provider-icons.svg");
const LOGO: &[u8] = include_bytes!("../../../src/assets/logo.svg");
const PROVIDERS: &str = "providers/";
/// The mark for a provider the sprite does not have.
const UNKNOWN: &str = "opencode";

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == crate::mascot::LOGO {
            return Ok(Some(Cow::Borrowed(LOGO)));
        }
        if let Some(icon) = crate::filetype::load(path).or_else(|| crate::caption::load(path)) {
            return Ok(Some(icon));
        }
        match path.strip_prefix(PROVIDERS).and_then(|file| file.strip_suffix(".svg")) {
            Some(id) => Ok(provider_icon(id).map(|svg| Cow::Owned(svg.into_bytes()))),
            None => icon(path),
        }
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

#[cfg(not(target_family = "wasm"))]
fn icon(path: &str) -> Result<Option<Cow<'static, [u8]>>> {
    gpui_kit::assets::AllAssets.load(path)
}

/// The kit fetches its icons from its makers' own server in a browser, so the ones used are in the page instead.
#[cfg(target_family = "wasm")]
fn icon(path: &str) -> Result<Option<Cow<'static, [u8]>>> {
    #[derive(rust_embed::RustEmbed)]
    #[folder = "icons"]
    struct Icons;
    let name = path.strip_prefix("icons/").unwrap_or(path);
    Ok(Icons::get(name).map(|icon| icon.data))
}

/// The path of a provider's mark; routes that share one with another provider use that one's.
pub fn provider_mark(provider: &str) -> SharedString {
    let shared = match provider {
        "ollama" => "ollama-cloud",
        "kimi-code-plan-global" | "kimi-code-plan-cn" => "kimi-for-coding",
        "alibaba-coding-plan" => "alibaba",
        "alibaba-coding-plan-cn" => "alibaba-cn",
        other => other,
    };
    format!("{PROVIDERS}{shared}.svg").into()
}

/// A symbol of the sprite as an SVG of its own, or the unknown provider's.
fn provider_icon(id: &str) -> Option<String> {
    symbol(id).or_else(|| symbol(UNKNOWN))
}

fn symbol(id: &str) -> Option<String> {
    let at = PROVIDER_ICONS.find(&format!("id=\"{id}\""))?;
    let open = PROVIDER_ICONS[..at].rfind("<symbol")?;
    let body = PROVIDER_ICONS[open..].find('>')? + open + 1;
    let close = PROVIDER_ICONS[body..].find("</symbol>")? + body;
    let head = &PROVIDER_ICONS[open..body];
    let view_box = head
        .split("viewBox=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or("0 0 40 40");
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{view_box}\">{}</svg>",
        &PROVIDER_ICONS[body..close]
    ))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui_kit::AssetSource as _;

    use super::{provider_icon, provider_mark};

    /// Every `icons/NAME.svg` the sources under `folder` name.
    fn named(folder: &Path, icons: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                named(&path, icons);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let quoted = text.split('"').filter(|part| part.starts_with("icons/"));
            icons.extend(quoted.filter(|part| part.ends_with(".svg")).map(str::to_string));
        }
    }

    #[test]
    fn a_browser_is_given_every_icon_used() {
        let app = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut icons: Vec<String> = gpui_kit::assets::Assets
            .list("icons/")
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect();
        named(&app.join("src"), &mut icons);
        let missing: Vec<String> = icons.into_iter().filter(|icon| !app.join(icon).exists()).collect();
        assert!(missing.is_empty(), "copy these from the kit into icons/: {missing:?}");
    }

    #[test]
    fn marks_come_from_the_sprite() {
        let anthropic = provider_icon("anthropic").unwrap_or_default();
        assert!(anthropic.starts_with("<svg") && anthropic.ends_with("</svg>") && anthropic.contains("<path"));
        assert_eq!(provider_icon("no-such-provider"), provider_icon("opencode"));
        assert_eq!(provider_mark("ollama"), "providers/ollama-cloud.svg");
    }
}

//! The kit's icons, and each provider's mark as `providers/<id>.svg`, cut from the web app's sprite.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

const PROVIDER_ICONS: &str = include_str!("../../../public/provider-icons.svg");
const PROVIDERS: &str = "providers/";
/// The mark for a provider the sprite does not have.
const UNKNOWN: &str = "opencode";

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path.strip_prefix(PROVIDERS).and_then(|file| file.strip_suffix(".svg")) {
            Some(id) => Ok(provider_icon(id).map(|svg| Cow::Owned(svg.into_bytes()))),
            None => gpui_kit::assets::AllAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::AllAssets.list(path)
    }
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
    use super::{provider_icon, provider_mark};

    #[test]
    fn marks_come_from_the_sprite() {
        let anthropic = provider_icon("anthropic").unwrap_or_default();
        assert!(anthropic.starts_with("<svg") && anthropic.ends_with("</svg>") && anthropic.contains("<path"));
        assert_eq!(provider_icon("no-such-provider"), provider_icon("opencode"));
        assert_eq!(provider_mark("ollama"), "providers/ollama-cloud.svg");
    }
}

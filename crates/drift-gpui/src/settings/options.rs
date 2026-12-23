//! A connected provider's own options the engine keeps: for now, caching Claude for an hour on the routes that can.

use drift_engine::api::settings::EngineSettings;
use drift_engine::session::turn::provider_options::{HOUR_CACHE_PROVIDERS, ProviderOptions};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div,
};

use crate::app::Shell;
use crate::design::{color, control, px, text_px};
use crate::i18n::t;

/// The options shown, once the engine said, and what went wrong saving them.
#[derive(Default)]
pub struct Options {
    current: Option<ProviderOptions>,
    error: Option<String>,
}

pub fn has_options(provider: &str) -> bool {
    HOUR_CACHE_PROVIDERS.contains(&provider)
}

impl Shell {
    fn options_state(&mut self) -> Option<&mut Options> {
        self.providers_state().map(|providers| &mut providers.options)
    }

    pub(super) fn read_provider_options(&mut self, provider: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let Ok(settings) = client.settings().await else { return };
            this.update(cx, |this, cx| {
                let Some(options) = this.options_state() else { return };
                let own = settings.provider_options.and_then(|mut all| all.remove(&provider));
                options.current = Some(own.unwrap_or_default());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Shows the change at once and takes it back if the engine refuses it.
    fn change_provider_options(&mut self, provider: String, next: ProviderOptions, cx: &mut Context<Self>) {
        let Some(options) = self.options_state() else { return };
        let Some(before) = options.current.replace(next.clone()) else {
            return;
        };
        options.error = None;
        cx.notify();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let change = EngineSettings {
                provider_options: Some([(provider.clone(), next.clone())].into()),
                ..Default::default()
            };
            let saved = client.put_settings(&change).await;
            this.update(cx, |this, cx| {
                let Some(options) = this.options_state() else { return };
                match saved {
                    Ok(saved) => {
                        let own = saved.provider_options.and_then(|mut all| all.remove(&provider));
                        options.current = Some(own.unwrap_or(next));
                    }
                    Err(error) => {
                        options.current = Some(before);
                        options.error = Some(error.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

pub fn render(options: &Options, provider: &str, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let current = options.current.as_ref()?;
    let mut description = t("drift.providers.options.hourCache.description").to_string();
    if provider == "anthropic" {
        description = format!("{description} {}", t("drift.providers.options.hourCache.subscription"));
    }
    let next = ProviderOptions {
        hour_cache: !current.hour_cache,
    };
    let provider = provider.to_string();
    let row = div()
        .id("provider-hour-cache")
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(8.))
        .cursor_pointer()
        .on_click(cx.listener(move |shell, _, _, cx| shell.change_provider_options(provider.clone(), next.clone(), cx)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(text_px(14.))
                        .text_color(color::ink())
                        .child(t("drift.providers.options.hourCache.title")),
                )
                .child(
                    div()
                        .text_size(text_px(12.))
                        .text_color(color::ink_faint())
                        .child(description),
                ),
        )
        .child(control::toggle("provider-hour-cache-switch", current.hour_cache));
    Some(
        div()
            .border_t_1()
            .border_color(color::edge().opacity(0.7))
            .px(px(12.))
            .pt(px(4.))
            .pb(px(8.))
            .child(
                div()
                    .pt(px(8.))
                    .text_size(text_px(10.9))
                    .text_color(color::ink_faint())
                    .child(t("drift.providers.options.title").to_uppercase()),
            )
            .child(row)
            .children(
                options
                    .error
                    .clone()
                    .map(|error| div().text_size(text_px(12.)).text_color(color::danger()).child(error)),
            )
            .into_any_element(),
    )
}

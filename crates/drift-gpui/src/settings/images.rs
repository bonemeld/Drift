//! Image generation: off at first, else the provider, who pays, its server, key and model, and the default size.

use std::rc::Rc;

use drift_engine::api::images::{ImageGenerationState, ImageKey};
use drift_engine::imagegen::{ImageGeneration, ImageProvider, Payment};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::fields::{self, Look};
use super::rows::{self, Dropdown};
use super::{Settings, tools};
use crate::app::Shell;
use crate::design::{color, corner_px, px, text_px, type_};
use crate::i18n::{t, t_with};

/// Offered as the default; the agent can still ask for any ratio or pixel size itself.
const SIZES: [&str; 6] = ["auto", "1:1", "3:2", "2:3", "16:9", "9:16"];

fn take(settings: &mut Settings, state: ImageGenerationState) {
    settings.images = Some(state);
}

impl Shell {
    pub fn read_image_generation(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.ask(async move { client.image_generation().await }, take, cx);
    }

    fn put_images(&mut self, chosen: ImageGeneration, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.ask(async move { client.put_image_generation(&chosen).await }, take, cx);
    }

    fn set_image_key(&mut self, provider: String, key: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let key = ImageKey { provider, key };
        self.ask(async move { client.set_image_key(&key).await }, take, cx);
    }
}

fn one_of(options: Vec<(SharedString, SharedString)>, selected: &str) -> Dropdown {
    Dropdown {
        options,
        selected: vec![selected.to_string().into()],
        label: None,
    }
}

/// A row whose dropdown changes one of the settings.
fn picked(
    id: &'static str,
    (title, description): (&'static str, String),
    dropdown: Dropdown,
    set: Rc<dyn Fn(&str) -> ImageGeneration>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    rows::row(id, t(title), description)
        .child(rows::dropdown(
            &format!("{id}-picker"),
            dropdown,
            Rc::new(move |shell, key, cx| shell.put_images(set(key), cx)),
            cx,
        ))
        .into_any_element()
}

/// A row whose box changes one of the settings.
fn typed(
    id: &'static str,
    (title, description): (&'static str, String),
    (given, placeholder): (&str, String),
    (set, window): (Rc<dyn Fn(String) -> ImageGeneration>, &mut Window),
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = Look {
        width: Some(224.),
        placeholder: placeholder.into(),
        code: true,
        ..Look::default()
    };
    let save: fields::Save = Rc::new(move |shell, text, cx| shell.put_images(set(text), cx));
    rows::row(id, t(title), description)
        .child(fields::saved(format!("{id}-field"), (given, look), save, window, cx))
        .into_any_element()
}

pub fn render(settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let state = settings.images.as_ref()?;
    let chosen = state
        .providers
        .iter()
        .find(|provider| provider.id == state.settings.provider);
    let mut lines = vec![provider_row(state, chosen, cx)];
    if let Some(provider) = chosen {
        lines.extend(provider_rows(&state.settings, provider, window, cx));
    }
    Some(rows::group(t("drift.settings.imageGeneration"), lines))
}

/// What choosing one does, or what the chosen provider still needs.
fn provider_note(chosen: Option<&ImageProvider>) -> String {
    match chosen {
        Some(provider) if !provider.ready => {
            t_with("drift.settings.imageGeneration.noKey", &[("provider", &provider.name)])
        }
        Some(provider) if provider.has_plan && !provider.has_key => t("drift.settings.imageGeneration.planOnly").into(),
        _ => t("drift.settings.imageGeneration.provider.description").into(),
    }
}

fn provider_row(state: &ImageGenerationState, chosen: Option<&ImageProvider>, cx: &mut Context<Shell>) -> AnyElement {
    let named = |provider: &ImageProvider| {
        let label = match provider.ready {
            true => provider.name.clone(),
            false => format!(
                "{} \u{b7} {}",
                provider.name,
                t("drift.settings.imageGeneration.needsKey")
            ),
        };
        (provider.id.clone().into(), label.into())
    };
    let options = [("off".into(), t("drift.settings.imageGeneration.off").into())]
        .into_iter()
        .chain(state.providers.iter().map(named))
        .collect();
    let kept = state.settings.clone();
    picked(
        "images",
        ("drift.settings.imageGeneration.provider.title", provider_note(chosen)),
        Dropdown {
            label: chosen.map(|provider| provider.name.clone().into()),
            ..one_of(options, &state.settings.provider)
        },
        Rc::new(move |key| ImageGeneration {
            provider: key.into(),
            model: String::new(),
            ..kept.clone()
        }),
        cx,
    )
}

fn provider_rows(
    settings: &ImageGeneration,
    provider: &ImageProvider,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut lines = Vec::new();
    if provider.has_plan && provider.has_key {
        lines.push(payment_row(settings, cx));
    }
    if let Some(address) = &provider.server {
        let (kept, id) = (settings.clone(), provider.id.clone());
        let set = Rc::new(move |address: String| {
            let mut next = kept.clone();
            next.servers.insert(id.clone(), address);
            next
        });
        let described = t_with(
            "drift.settings.imageGeneration.server.description",
            &[("provider", &provider.name)],
        );
        lines.push(typed(
            "image-server",
            ("drift.settings.imageGeneration.server.title", described),
            (address, String::new()),
            (set, window),
            cx,
        ));
    }
    if provider.access != "server" || provider.id == "compatible" {
        lines.push(key_row(provider, window, cx));
    }
    lines.push(model_row(settings, provider, window, cx));
    let kept = settings.clone();
    let sizes = SIZES.iter().map(|&size| {
        let label = match size {
            "auto" => t("drift.settings.imageGeneration.size.auto"),
            size => size,
        };
        (size.into(), label.into())
    });
    lines.push(picked(
        "image-size",
        (
            "drift.settings.imageGeneration.size.title",
            t("drift.settings.imageGeneration.size.description").into(),
        ),
        one_of(sizes.collect(), &settings.size),
        Rc::new(move |key| ImageGeneration {
            size: key.into(),
            ..kept.clone()
        }),
        cx,
    ));
    lines
}

/// OpenAI with both a ChatGPT sign-in and an API key: which pays first.
fn payment_row(settings: &ImageGeneration, cx: &mut Context<Shell>) -> AnyElement {
    let selected = match settings.openai_first {
        Payment::Plan => "plan",
        Payment::ApiKey => "apiKey",
    };
    let kept = settings.clone();
    picked(
        "image-payment",
        (
            "drift.settings.imageGeneration.payFirst.title",
            t("drift.settings.imageGeneration.payFirst.description").into(),
        ),
        one_of(
            vec![
                ("plan".into(), t("drift.settings.imageGeneration.payFirst.plan").into()),
                (
                    "apiKey".into(),
                    t("drift.settings.imageGeneration.payFirst.apiKey").into(),
                ),
            ],
            selected,
        ),
        Rc::new(move |key| ImageGeneration {
            openai_first: match key {
                "apiKey" => Payment::ApiKey,
                _ => Payment::Plan,
            },
            ..kept.clone()
        }),
        cx,
    )
}

fn key_note(provider: &ImageProvider) -> &'static str {
    t(match provider.access.as_str() {
        _ if provider.from_environment => "drift.settings.imageGeneration.key.environment",
        "catalog" => "drift.settings.imageGeneration.key.catalogDescription",
        "server" => "drift.settings.imageGeneration.key.serverDescription",
        _ => "drift.settings.imageGeneration.key.description",
    })
}

/// The key images are paid with: typed once, then shown only by its last characters.
fn key_row(provider: &ImageProvider, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let row = rows::row(
        "image-key",
        t("drift.settings.imageGeneration.key.title"),
        key_note(provider),
    );
    let id = provider.id.clone();
    if let Some(key) = &provider.key {
        let shown = div()
            .rounded(corner_px(6.))
            .bg(color::raised())
            .px(px(8.))
            .py(px(4.))
            .font_family(type_::code_font())
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .child(key.clone());
        let remove = rows::button("image-key-remove", t("drift.settings.imageGeneration.key.remove"))
            .on_click(cx.listener(move |shell, _, _, cx| shell.set_image_key(id.clone(), String::new(), cx)));
        return row.child(shown).child(remove).into_any_element();
    }
    let look = Look {
        width: Some(160.),
        placeholder: t("drift.settings.imageGeneration.key.placeholder").into(),
        masked: true,
        ..Look::default()
    };
    let input = fields::draft(format!("image-key-{id}"), &look, window, cx);
    let ready = !fields::text(&input, cx).is_empty();
    let field = fields::boxed(&input, &look);
    let submit: fields::Submit = Rc::new(move |shell, window, cx| {
        let key = fields::text(&input, cx);
        if !key.is_empty() {
            shell.set_image_key(id.clone(), key, cx);
            fields::clear(&input, window, cx);
        }
    });
    let save = tools::submit_button(
        "image-key-save",
        "drift.settings.imageGeneration.key.save",
        ready,
        &submit,
        cx,
    );
    row.child(fields::form([field, save], submit, cx)).into_any_element()
}

/// What an empty typed model means for the provider.
fn typed_note(provider: &ImageProvider) -> String {
    match (provider.id.as_str(), provider.models.first()) {
        ("comfyui", _) => t("drift.settings.imageGeneration.model.firstCheckpoint").into(),
        ("sdwebui", _) => t("drift.settings.imageGeneration.model.loaded").into(),
        (_, Some(model)) => t_with("drift.settings.imageGeneration.model.typedDefault", &[("model", model)]),
        _ => t("drift.settings.imageGeneration.model.required").into(),
    }
}

fn model_row(
    settings: &ImageGeneration,
    provider: &ImageProvider,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let title = "drift.settings.imageGeneration.model.title";
    let first = provider.models.first().cloned().unwrap_or_default();
    let kept = settings.clone();
    let set = move |model: String| ImageGeneration { model, ..kept.clone() };
    if provider.typed {
        return typed(
            "image-model",
            (title, typed_note(provider)),
            (&settings.model, first),
            (Rc::new(set), window),
            cx,
        );
    }
    let selected = if settings.model.is_empty() {
        &first
    } else {
        &settings.model
    };
    let named = |model: &String| (model.clone().into(), model.clone().into());
    picked(
        "image-model",
        (title, t("drift.settings.imageGeneration.model.description").into()),
        one_of(provider.models.iter().map(named).collect(), selected),
        Rc::new(move |key| set(key.to_string())),
        cx,
    )
}

//! One model's limits, abilities and prices, and its own compaction point, opened from the model manager.

use std::collections::BTreeMap;

use drift_types::api::EngineSettings;
use drift_types::api::providers::ProviderStatus;
use drift_types::catalog::{Cost, Model};
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, svg,
};

use crate::app::Shell;
use crate::design::{color, corner_px, icon_px, px, text_px};
use crate::i18n::{t, t_with};
use crate::modal::Modal;

/// The sizes a model's own compaction point may be set to, below its window's own point.
const COMPACT_SIZES: [u64; 7] = [100_000, 150_000, 200_000, 300_000, 400_000, 600_000, 800_000];

pub struct Details {
    provider: String,
    model: String,
    /// Each model's own compaction point by `provider/model`, once the engine said.
    chosen: Option<BTreeMap<String, u64>>,
    error: Option<String>,
}

impl Details {
    fn key(&self) -> String {
        format!("{}/{}", self.provider, self.model)
    }
}

impl Shell {
    pub fn open_model_details(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(Modal::Models(models)) = &mut self.modal.open else {
            return;
        };
        let Some((provider, model)) = id.split_once('/') else {
            return;
        };
        models.details = Some(Details {
            provider: provider.into(),
            model: model.into(),
            chosen: None,
            error: None,
        });
        cx.notify();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let chosen = client.settings().await.ok().and_then(|settings| settings.model_compact);
            this.update(cx, |this, cx| {
                if let Some(details) = this.details() {
                    details.chosen = Some(chosen.unwrap_or_default());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn details(&mut self) -> Option<&mut Details> {
        match &mut self.modal.open {
            Some(Modal::Models(models)) => models.details.as_mut(),
            _ => None,
        }
    }

    /// Keeps the choice shown and takes it back when the engine refuses it; `None` follows General's setting.
    fn pick_compact(&mut self, size: Option<u64>, cx: &mut Context<Self>) {
        let Some(details) = self.details() else { return };
        let Some(before) = details.chosen.clone() else { return };
        let mut next = before.clone();
        match size {
            Some(size) => next.insert(details.key(), size),
            None => next.remove(&details.key()),
        };
        details.chosen = Some(next.clone());
        details.error = None;
        cx.notify();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let change = EngineSettings {
                model_compact: Some(next.clone()),
                ..Default::default()
            };
            let saved = client.put_settings(&change).await;
            this.update(cx, |this, cx| {
                if let Some(details) = this.details() {
                    match saved {
                        Ok(saved) => details.chosen = Some(saved.model_compact.unwrap_or(next)),
                        Err(error) => {
                            details.chosen = Some(before);
                            details.error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

/// The models that compact, newest first.
fn newest<'a>(of: &[&'a ProviderStatus]) -> Vec<&'a Model> {
    let mut models: Vec<&Model> = of.iter().flat_map(|provider| provider.models.values()).collect();
    models.retain(|model| model.mode.is_none() && model.compaction_point() > 0);
    models.sort_by(|left, right| right.release_date.cmp(&left.release_date));
    models
}

/// "Opus 5.6 at 400k": where the newest model of two connected providers compacts, or of one, with a second that
/// compacts elsewhere.
pub fn compaction_examples(providers: &[ProviderStatus]) -> Option<String> {
    let connected: Vec<&ProviderStatus> = providers.iter().filter(|provider| provider.connected).collect();
    let mut picked: Vec<&Model> = connected
        .iter()
        .filter_map(|provider| newest(&[*provider]).first().copied())
        .take(2)
        .collect();
    if let [only] = picked[..] {
        let elsewhere = |model: &&Model| model.compaction_point() != only.compaction_point();
        picked.extend(newest(&connected).into_iter().find(elsewhere));
    }
    let said = picked.iter().map(|model| {
        let tokens = format_tokens(model.compaction_point());
        t_with(
            "drift.settings.compactAt.example",
            &[("model", &model.name), ("tokens", &tokens)],
        )
    });
    let examples = said.collect::<Vec<_>>().join(", ");
    (!examples.is_empty()).then(|| t_with("drift.settings.compactAt.examples", &[("examples", &examples)]))
}

/// `400k`, `1M`, `1.05M`.
fn format_tokens(tokens: u64) -> String {
    match tokens >= 1_000_000 {
        true => {
            let millions = format!("{:.2}", tokens as f64 / 1e6);
            format!("{}M", millions.trim_end_matches('0').trim_end_matches('.'))
        }
        false => format!("{}k", (tokens as f64 / 1000.).round()),
    }
}

pub fn render(shell: &Shell, details: &Details, cx: &mut Context<Shell>) -> AnyElement {
    let provider = shell.providers.iter().find(|provider| provider.id == details.provider);
    let model = provider.and_then(|provider| provider.models.get(&details.model));
    let title = model.map_or_else(|| details.model.clone(), |model| model.name.clone());
    let back = div()
        .id("details-close")
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(
            svg()
                .path("icons/x.svg")
                .size(icon_px(16.))
                .text_color(color::ink_faint()),
        )
        .on_click(cx.listener(|shell, _, _, cx| shell.close_modal(cx)));
    let head = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(16.))
        .px(px(24.))
        .pt(px(24.))
        .pb(px(16.))
        .child(
            div()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(text_px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(text_px(12.))
                        .text_color(color::ink_faint())
                        .child(provider.map(|provider| provider.name.clone()).unwrap_or_default()),
                ),
        )
        .child(back);
    let body = model.map(|model| {
        div()
            .id("details-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(24.))
            .pb(px(24.))
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(capabilities(model))
            .child(limits(model))
            .child(compact_row(details, model, cx))
            .children(
                details
                    .error
                    .clone()
                    .map(|error| div().text_size(text_px(12.)).text_color(color::danger()).child(error)),
            )
            .child(prices(&model.cost))
    });
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(head)
        .children(body)
        .into_any_element()
}

fn capabilities(model: &Model) -> impl IntoElement {
    let abilities = [
        ("drift.model.details.images", model.attachment),
        ("drift.model.details.pdfs", model.pdf),
        ("drift.model.details.reasoning", model.reasoning),
        ("drift.model.details.toolSearch", model.tool_search),
    ];
    div()
        .flex()
        .flex_wrap()
        .gap(px(8.))
        .children(abilities.into_iter().map(|(label, supported)| {
            let (icon, ink): (&str, Hsla) = match supported {
                true => ("icons/check.svg", color::ink_muted()),
                false => ("icons/x.svg", color::ink_faint()),
            };
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(corner_px(6.))
                .border_1()
                .border_color(color::edge().opacity(0.7))
                .px(px(8.))
                .py(px(4.))
                .text_size(text_px(12.))
                .text_color(ink)
                .child(svg().path(icon).size(icon_px(12.)).text_color(ink))
                .child(t(label))
        }))
}

fn limits(model: &Model) -> impl IntoElement {
    let limit = |label: &'static str, value: u64| {
        div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(text_px(24.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(format_tokens(value)),
            )
            .child(
                div()
                    .mt(px(4.))
                    .text_size(text_px(12.))
                    .text_color(color::ink_faint())
                    .child(t(label)),
            )
    };
    div()
        .flex()
        .gap(px(16.))
        .rounded(corner_px(12.))
        .bg(color::surface().opacity(0.6))
        .p(px(16.))
        .child(limit("drift.model.details.window", model.limit.context))
        .children((model.limit.output > 0).then(|| limit("drift.model.details.output", model.limit.output)))
}

/// The model's compaction point: the General setting's, or a size below the window's own point.
fn compact_row(details: &Details, model: &Model, cx: &mut Context<Shell>) -> impl IntoElement {
    let own = model.own_compaction_point();
    let chosen = details
        .chosen
        .as_ref()
        .and_then(|chosen| chosen.get(&details.key()).copied());
    let inherited: SharedString = match chosen {
        Some(_) => t("drift.model.details.compactsAt.inherited").into(),
        None => {
            let at = match model.limit.compact {
                0 => own,
                compact => compact,
            };
            t_with(
                "drift.model.details.compactsAt.inheritedAt",
                &[("tokens", &format_tokens(at))],
            )
            .into()
        }
    };
    let control = match own > COMPACT_SIZES[0] {
        true => {
            let label = chosen.map_or_else(|| inherited.clone(), |size| format_tokens(size).into());
            let sizes: Vec<u64> = COMPACT_SIZES.into_iter().filter(|size| *size < own).collect();
            let shell = cx.entity().downgrade();
            Button::new("details-compact")
                .outline()
                .small()
                .label(label)
                .dropdown_caret(true)
                .disabled(details.chosen.is_none())
                .dropdown_menu_with_anchor(gpui_kit::Anchor::TopRight, move |menu, _, _| {
                    let options = std::iter::once((None, inherited.clone()))
                        .chain(sizes.iter().map(|size| (Some(*size), format_tokens(*size).into())));
                    options.fold(menu.min_w(px(200.)), |menu, (size, label)| {
                        let shell = shell.clone();
                        let item = crate::menus::entry(label)
                            .checked(size == chosen)
                            .on_click(move |_, _, cx| {
                                shell.update(cx, |shell, cx| shell.pick_compact(size, cx)).ok();
                            });
                        menu.item(item)
                    })
                })
                .into_any_element()
        }
        false => div()
            .text_size(text_px(14.))
            .child(format_tokens(own))
            .into_any_element(),
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .border_t_1()
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .py(px(16.))
        .child(
            div()
                .min_w_0()
                .child(
                    div()
                        .text_size(text_px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(t("drift.model.details.compactsAt")),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(text_px(12.))
                        .text_color(color::ink_faint())
                        .child(t("drift.model.details.compactsAt.description")),
                ),
        )
        .child(control)
}

fn prices(cost: &Cost) -> impl IntoElement {
    let heading = div()
        .text_size(text_px(14.))
        .font_weight(FontWeight::MEDIUM)
        .child(t("drift.model.details.price"));
    if cost.input == 0. && cost.output == 0. {
        let free = div()
            .mt(px(8.))
            .text_size(text_px(14.))
            .text_color(color::ink_muted())
            .child(t("drift.model.details.free"));
        return div().child(heading).child(free);
    }
    let columns = [
        "drift.model.details.price.context",
        "drift.model.details.price.input",
        "drift.model.details.price.output",
        "drift.model.details.price.read",
        "drift.model.details.price.write",
    ];
    let header = price_row(columns.map(|key| t(key).to_string()), color::ink_faint());
    let base = [cost.input, cost.output, cost.cache_read, cost.cache_write];
    let mut rows = vec![price_row(
        prices_with(t("drift.model.details.price.base").into(), base),
        color::ink_muted(),
    )];
    rows.extend(cost.tiers.iter().map(|tier| {
        let label = t_with(
            "drift.model.details.price.above",
            &[("tokens", &format_tokens(tier.above))],
        );
        let values = [tier.input, tier.output, tier.cache_read, tier.cache_write];
        price_row(prices_with(label, values), color::ink_muted())
    }));
    div()
        .child(heading)
        .child(div().mt(px(12.)).text_size(text_px(12.)).child(header).children(rows))
}

fn prices_with(label: String, values: [f64; 4]) -> [String; 5] {
    let price = |value: f64| {
        let text = format!("{value:.4}");
        format!("${}", text.trim_end_matches('0').trim_end_matches('.'))
    };
    [
        label,
        price(values[0]),
        price(values[1]),
        price(values[2]),
        price(values[3]),
    ]
}

fn price_row(cells: [String; 5], ink: Hsla) -> impl IntoElement {
    let mut cells = cells.into_iter();
    let first = cells.next().unwrap_or_default();
    div()
        .flex()
        .items_center()
        .py(px(10.))
        .border_b_1()
        .border_color(color::edge().opacity(0.4))
        .text_color(ink)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(color::ink_faint())
                .child(first),
        )
        .children(cells.map(|cell| div().w(px(72.)).flex_shrink_0().text_right().child(cell)))
}

#[cfg(test)]
mod tests {
    use super::format_tokens;

    #[test]
    fn tokens_read_short() {
        assert_eq!(format_tokens(400_000), "400k");
        assert_eq!(format_tokens(1_000_000), "1M");
        assert_eq!(format_tokens(1_050_000), "1.05M");
        assert_eq!(format_tokens(128_000), "128k");
    }
}

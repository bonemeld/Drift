//! A reply the provider's safety filter ended: what the provider said about it, what was new in the request it
//! refused (the likeliest trigger), and a retry on the model it suggests, which Drift only offers.

use drift_types::session::{MessageStatus, ModelRef, Part, Role};
use gpui_kit::{
    AnyElement, Div, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div,
};

use super::{Scene, TranscriptEvent, message};
use crate::design::{color, corner_px, px, text_px, type_};
use crate::i18n::{t, t_with};
use crate::tools::Call;

/// How much of a prompt the trigger list shows.
const PREVIEW_CHARS: usize = 280;

/// What was new in a refused request: the prompts since the last reply that was accepted, their files, and the
/// results of the calls just before it.
#[derive(Default)]
struct Trigger {
    prompts: Vec<String>,
    files: Vec<String>,
    tools: Vec<(String, bool)>,
}

fn trigger(scene: &Scene, index: usize) -> Option<Trigger> {
    let mut found = Trigger::default();
    for message in scene.transcript.messages[..index].iter().rev() {
        if message.info.role == Role::User {
            let text = message::text(message);
            if !text.trim().is_empty() {
                found.prompts.push(text);
            }
            found
                .files
                .extend(message.parts.iter().filter_map(|row| match &row.part {
                    Part::File { name, .. } => Some(name.clone()),
                    _ => None,
                }));
            continue;
        }
        found.tools = message
            .parts
            .iter()
            .filter_map(|row| Call::of(&row.part))
            .map(|call| {
                let label = call.label();
                let said = format!("{} {}", label.title, label.subtitle).trim().to_string();
                (said, label.mono)
            })
            .collect();
        // A reply that failed before it said anything was never accepted either; the search goes on past it.
        if !found.tools.is_empty() || message.info.status == MessageStatus::Done {
            break;
        }
    }
    found.prompts.reverse();
    let empty = found.prompts.is_empty() && found.files.is_empty() && found.tools.is_empty();
    (!empty).then_some(found)
}

fn category(name: &str) -> String {
    let key = match name {
        "cyber" => "drift.refusal.category.cyber",
        "bio" => "drift.refusal.category.bio",
        "frontier_llm" => "drift.refusal.category.frontier_llm",
        "reasoning_extraction" => "drift.refusal.category.reasoning_extraction",
        "general_harms" => "drift.refusal.category.general_harms",
        _ => return name.to_string(),
    };
    t(key).to_string()
}

fn small(text: impl Into<SharedString>) -> Div {
    div().text_size(text_px(12.)).child(text.into())
}

fn trigger_list(found: Trigger) -> AnyElement {
    let prompts = found.prompts.into_iter().map(|prompt| {
        let shown = match prompt.chars().count() > PREVIEW_CHARS {
            true => format!("{}...", prompt.chars().take(PREVIEW_CHARS).collect::<String>()),
            false => prompt,
        };
        small(format!("{}: {shown}", t("drift.refusal.prompt")))
    });
    let files =
        (!found.files.is_empty()).then(|| small(t_with("drift.refusal.files", &[("files", &found.files.join(", "))])));
    let tools = (!found.tools.is_empty()).then(|| {
        let rows = found.tools.into_iter().map(|(said, mono)| {
            let row = small(said).truncate();
            match mono {
                true => row.font_family(type_::code_font()),
                false => row,
            }
        });
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(small(t("drift.refusal.tools")).text_color(color::ink_faint()))
            .child(div().pl(px(12.)).flex().flex_col().gap(px(2.)).children(rows))
    });
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.))
        .border_t_1()
        .border_color(color::danger().opacity(0.25))
        .pt(px(8.))
        .text_color(color::ink_muted())
        .child(small(t("drift.refusal.newHeading")).text_color(color::ink_faint()))
        .children(prompts)
        .children(files)
        .children(tools)
        .into_any_element()
}

/// The model the provider suggests, when it is another one the catalog has.
fn suggested(scene: &Scene, index: usize) -> Option<(ModelRef, String)> {
    let info = &scene.transcript.messages[index].info;
    let model = info.refusal.as_ref()?.model.clone()?;
    let current = info.model.as_ref()?;
    if model == current.model {
        return None;
    }
    let suggested = ModelRef {
        provider: current.provider.clone(),
        model,
    };
    let name = scene
        .transcript
        .models
        .get(&format!("{}/{}", suggested.provider, suggested.model))?;
    Some((suggested.clone(), name.clone()))
}

pub fn notice(scene: &Scene, index: usize, text: String) -> AnyElement {
    let info = &scene.transcript.messages[index].info;
    let refusal = info.refusal.as_ref();
    let area = refusal
        .and_then(|refusal| refusal.category.as_deref())
        .map(|name| small(t_with("drift.refusal.category", &[("category", &category(name))])));
    let explanation = refusal
        .and_then(|refusal| refusal.explanation.clone())
        .map(|said| small(said).text_color(color::ink_muted()));
    let retry = (!info.summary)
        .then(|| suggested(scene, index))
        .flatten()
        .map(|(model, name)| {
            let entity = scene.entity.clone();
            div()
                .id(SharedString::from(format!("refusal-retry-{}", info.id)))
                .rounded(corner_px(6.))
                .border_1()
                .border_color(color::danger().opacity(0.4))
                .px(px(8.))
                .py(px(4.))
                .text_size(text_px(12.))
                .cursor_pointer()
                .hover(|button| button.bg(color::danger().opacity(0.15)))
                .on_click(move |_, _, cx| {
                    let retry = TranscriptEvent::RetryOn(model.clone());
                    entity.update(cx, |_, cx| cx.emit(retry));
                })
                .child(t_with("drift.refusal.retry", &[("model", &name)]))
        });
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(8.))
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::danger().opacity(0.4))
        .bg(color::danger().opacity(0.1))
        .px(px(12.))
        .py(px(8.))
        .text_size(text_px(14.))
        .text_color(color::danger())
        .child(text)
        .children(area)
        .children(explanation)
        .children(trigger(scene, index).map(trigger_list))
        .children(retry)
        .into_any_element()
}

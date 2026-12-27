//! The line a turn shows while it waits to try its request again: what the provider said, when the next attempt
//! goes and which it is, and a way onto another model.

use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    div,
};

use super::{Scene, TranscriptEvent};
use crate::design::{color, control, corner_px, motion, px, text_px};
use crate::i18n::{t, t_with};

/// How much of what the provider said the line shows.
const SAID_CHARS: usize = 80;

pub struct Retrying {
    pub attempt: u32,
    pub message: String,
    /// When the next attempt goes, in milliseconds since 1970.
    pub next_at: i64,
}

/// What the provider said, shortened, and "Retrying in 4s - attempt #2".
fn wording(retry: &Retrying, now: i64) -> (String, String) {
    let said = match retry.message.trim() {
        "" => t("drift.chat.retry.providerRejected").to_string(),
        said => said.to_string(),
    };
    let said = match said.chars().count() > SAID_CHARS {
        true => format!("{}...", said.chars().take(SAID_CHARS).collect::<String>()),
        false => said,
    };
    let seconds = ((retry.next_at - now) as f64 / 1000.).round().max(0.) as i64;
    let when = match seconds {
        0 => t("drift.chat.retry.now").to_string(),
        _ => t_with("drift.chat.retry.inSeconds", &[("seconds", &seconds.to_string())]),
    };
    let info = t_with(
        "drift.chat.retry.info",
        &[("retry", &when), ("attempt", &retry.attempt.to_string())],
    );
    (said, info)
}

pub fn line(scene: &Scene, retry: &Retrying) -> AnyElement {
    let (said, info) = wording(retry, scene.now);
    let whole = retry.message.trim();
    let shortened = whole.chars().count() > SAID_CHARS;
    let words = div().id("retry-said").child(said);
    let words = match shortened {
        true => control::hinted(words, whole.to_string()),
        false => words,
    };
    let dot = div()
        .id("retry-dot")
        .mt(px(6.))
        .size(px(8.))
        .flex_shrink_0()
        .rounded_full()
        .bg(color::danger());
    let entity = scene.entity.clone();
    let switch = div()
        .id("retry-switch")
        .flex_shrink_0()
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::danger().opacity(0.4))
        .px(px(8.))
        .py(px(4.))
        .text_size(text_px(12.))
        .cursor_pointer()
        .hover(|button| button.bg(color::danger().opacity(0.15)))
        .on_click(move |_, _, cx| entity.update(cx, |_, cx| cx.emit(TranscriptEvent::SwitchRetryModel)))
        .child(t("drift.chat.retry.switchModel"));
    div()
        .mt(px(12.))
        .flex()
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
        .child(motion::breathe(dot, "retry-pulse"))
        .child(
            div().flex_1().min_w_0().child(words).child(
                div()
                    .mt(px(2.))
                    .text_size(text_px(12.))
                    .text_color(color::danger().opacity(0.75))
                    .child(info),
            ),
        )
        .child(switch)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Retrying, wording};

    #[test]
    fn the_line_counts_down_to_the_next_attempt() {
        let retry = Retrying {
            attempt: 2,
            message: "  ".into(),
            next_at: 10_400,
        };
        let (said, info) = wording(&retry, 6_000);
        assert_eq!(said, "The provider did not accept the request");
        assert_eq!(info, "Retrying in 4s - attempt #2");
        assert_eq!(wording(&retry, 11_000).1, "Retrying - attempt #2");
    }
}

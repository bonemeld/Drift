//! Light crossing words while what they name is at work.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, ElementId, HighlightStyle, Hsla, IntoElement as _,
    ParentElement as _, Styled as _, StyledText,
};

use super::{color, motion};

const CROSSING: Duration = Duration::from_millis(1200);
/// A longer text is cut off by its row, so the light goes no further than this many characters.
const SEEN: usize = 100;

/// `text` in `host`, faint, with the ink's own light crossing it.
pub fn shimmer(host: Div, id: impl Into<ElementId>, text: impl Into<String>) -> AnyElement {
    shimmer_in(host, id, text, color::ink())
}

/// [`shimmer`] with light of another colour; plain faint text when animations are off.
pub fn shimmer_in(host: Div, id: impl Into<ElementId>, text: impl Into<String>, light: Hsla) -> AnyElement {
    let (text, rest) = (text.into(), color::ink_faint());
    let host = host.text_color(rest);
    if !motion::enabled() {
        return host.child(text).into_any_element();
    }
    host.with_animation(id, Animation::new(CROSSING).repeat(), move |host, passed| {
        let shades = lit(&text, passed).map(|(at, share)| {
            let shade = HighlightStyle {
                color: Some(rest.blend(light.opacity(share))),
                ..Default::default()
            };
            (at, shade)
        });
        host.child(StyledText::new(text.clone()).with_highlights(shades.collect::<Vec<_>>()))
    })
    .into_any_element()
}

/// The characters with light on them, and how much, `passed` of the way through one crossing. The light starts and
/// ends well outside the text, so there is a rest between crossings.
fn lit(text: &str, passed: f32) -> impl Iterator<Item = (Range<usize>, f32)> {
    let count = text.chars().take(SEEN).count();
    let (reach, from, way) = match count {
        0..=4 => (2.2, -1.5, 4.),
        _ => (5.2, -0.8, 2.6),
    };
    let middle = (from + way * passed) * count as f32;
    text.char_indices()
        .take(count)
        .enumerate()
        .filter_map(move |(nth, (at, character))| {
            let share = 1. - (nth as f32 + 0.5 - middle).abs() / reach;
            (share > 0.).then(|| (at..at + character.len_utf8(), share))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_crosses_whole_characters_and_rests_outside_them() {
        let text = "Rüns 2 commands";
        assert!(lit(text, 0.).next().is_none() && lit(text, 1.).next().is_none());
        let middle: Vec<_> = lit(text, 0.5).collect();
        assert!(middle.iter().all(|(at, _)| text.get(at.clone()).is_some()));
        let brightest = middle.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        assert_eq!(
            &text[brightest.0.clone()],
            "c",
            "half way through, the light is on the middle character"
        );
    }
}

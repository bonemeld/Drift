//! The message the keyboard is on: ringed, walked with the message shortcuts, copied with Ctrl+C, let go with Escape.

use drift_types::session::Role;
use gpui_kit::{AnyElement, Context, IntoElement as _, Styled as _, div};

use super::{Transcript, message};
use crate::design::{color, corner_px, px};

/// The row one step from `from` that `eligible` takes; `from` itself when it is only where the walk starts.
fn step(from: usize, starting: bool, forward: bool, rows: usize, eligible: impl Fn(usize) -> bool) -> Option<usize> {
    match (forward, starting) {
        (true, _) => (from + usize::from(!starting)..rows).find(|at| eligible(*at)),
        (false, _) => (0..(from + usize::from(starting)).min(rows))
            .rev()
            .find(|at| eligible(*at)),
    }
}

impl Transcript {
    /// Moves the ring to the next message, or the one before, among prompts alone when `prompts`; the first press
    /// takes the one in view.
    pub fn walk(&mut self, forward: bool, prompts: bool, cx: &mut Context<Self>) {
        let ringed = self.cursor.as_ref().and_then(|id| self.index(id));
        let scroller = self.scroller.read(cx);
        let in_view = match scroller.is_scrolled_up() {
            true => scroller.logical_scroll_top().item_ix,
            false => self.rows.saturating_sub(1),
        };
        let eligible = |at: usize| match prompts {
            true => self.messages[at].info.role == Role::User,
            false => !self.silent(at),
        };
        let next = step(
            ringed.unwrap_or(in_view),
            ringed.is_none(),
            forward,
            self.rows,
            eligible,
        );
        if let Some(at) = next {
            self.ring(at, cx);
            self.scroller.update(cx, |scroller, cx| {
                scroller.scroll_to_item(at, cx);
            });
        }
    }

    pub fn walk_to_first(&mut self, cx: &mut Context<Self>) {
        if self.rows > 0 {
            self.ring(0, cx);
            self.seek(0, cx);
        }
    }

    pub fn walk_to_last(&mut self, cx: &mut Context<Self>) {
        if let Some(at) = (0..self.rows).rev().find(|at| !self.silent(*at)) {
            self.ring(at, cx);
            self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        }
    }

    pub(super) fn ring(&mut self, at: usize, cx: &mut Context<Self>) {
        self.cursor = Some(self.messages[at].info.id.clone());
        cx.notify();
    }

    /// Takes the ring away; whether there was one.
    pub fn let_go(&mut self, cx: &mut Context<Self>) -> bool {
        let ringed = self.cursor.take().is_some();
        if ringed {
            cx.notify();
        }
        ringed
    }

    /// The ringed message's words, as its Copy button copies them.
    pub fn ringed_text(&self) -> Option<String> {
        let at = self.index(self.cursor.as_ref()?)?;
        Some(message::text(&self.messages[at]))
    }

    /// The ring around message `id`'s row, over it so nothing moves.
    pub(super) fn ring_for(&self, id: &str) -> Option<AnyElement> {
        (self.cursor.as_deref() == Some(id)).then(|| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(-10.))
                .right(px(-10.))
                .rounded(corner_px(8.))
                .border_1()
                .border_color(color::accent().opacity(0.6))
                .into_any_element()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn a_walk_starts_in_view_and_skips_what_draws_nothing() {
        let odd = |at: usize| at % 2 == 1;
        assert_eq!(step(4, true, false, 6, odd), Some(3));
        assert_eq!(step(5, true, false, 6, odd), Some(5));
        assert_eq!(step(5, false, false, 6, odd), Some(3));
        assert_eq!(step(1, true, true, 6, odd), Some(1));
        assert_eq!(step(1, false, true, 6, odd), Some(3));
        assert_eq!(step(5, false, true, 6, odd), None);
        assert_eq!(step(1, false, false, 6, odd), None);
    }
}

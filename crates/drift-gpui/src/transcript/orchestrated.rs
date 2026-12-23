//! The status an orchestrator ends each reply with, for the engine that keeps it going: taken out of its words and
//! shown as a note.

use drift_types::session::{MessageWithParts, Part, PartRow, Role};
use gpui_kit::{AnyElement, IntoElement as _, ParentElement as _, Styled as _, div};
use serde::Deserialize;

use super::Scene;
use super::note::Note;
use crate::design::{color, px, text_px};
use crate::i18n::t;

const AGENT: &str = "orchestrator";
const OPEN: &str = "<orchestrator_status>";
const CLOSE: &str = "</orchestrator_status>";
/// The engine's `drive::MAX_ROUNDS`: how often it prompts again for one prompt of the user's.
const ROUNDS: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Working,
    Done,
    Blocked,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Status {
    state: State,
    #[serde(default)]
    headline: String,
}

/// `text` without its status blocks, one still being written among them.
pub fn prose(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains(OPEN) {
        return text.into();
    }
    let mut said = String::new();
    let mut rest = text;
    while let Some((before, block)) = rest.split_once(OPEN) {
        said.push_str(before);
        rest = block.split_once(CLOSE).map_or("", |(_, after)| after);
    }
    said.push_str(rest);
    said.truncate(said.trim_end().len());
    said.into()
}

/// The status `text` ends with; none when words follow it or it is not one.
fn status(text: &str) -> Option<Status> {
    let (_, block) = text.rsplit_once(OPEN)?;
    let (status, after) = block.split_once(CLOSE)?;
    after.trim().is_empty().then(|| serde_json::from_str(status).ok())?
}

/// The note for the status an orchestrator's reply ends with, on the user's side, as the engine answers it for them.
pub fn note(scene: &Scene, index: usize, row: &PartRow, text: &str) -> Option<AnyElement> {
    let messages = &scene.transcript.messages;
    if messages[index].info.agent.as_deref() != Some(AGENT) {
        return None;
    }
    let status = status(text)?;
    let (icon, label) = match status.state {
        State::Working => ("icons/arrow-up-right.svg", "drift.orchestrator.state.working"),
        State::Done => ("icons/check.svg", "drift.orchestrator.state.done"),
        State::Blocked => ("icons/info.svg", "drift.orchestrator.state.blocked"),
    };
    let mut note = Note::new(&row.id, icon, t(label), status.headline.clone());
    if !status.headline.is_empty() {
        note = note.body(div().text_color(color::ink()).child(status.headline));
    }
    let stopped = status.state == State::Working
        && index + 1 == messages.len()
        && !scene.transcript.running
        && nudges(messages) >= ROUNDS;
    let paused = stopped.then(|| {
        div()
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .child(t("drift.orchestrator.paused.message"))
    });
    let note = div()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(4.))
        .child(note.render(scene, index))
        .children(paused);
    Some(note.into_any_element())
}

/// How often the engine has prompted since the user last did.
fn nudges(messages: &[MessageWithParts]) -> usize {
    let own = |message: &&MessageWithParts| {
        let typed = |row: &PartRow| matches!(row.part, Part::Text { .. } | Part::File { .. });
        !message.parts.iter().any(typed)
    };
    messages
        .iter()
        .rev()
        .filter(|message| message.info.role == Role::User)
        .take_while(own)
        .filter(|message| message.parts.iter().any(|row| matches!(row.part, Part::Nudge { .. })))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DONE: &str =
        "All merged.\n\n<orchestrator_status>\n{\"state\":\"done\",\"headline\":\"Merged\"}\n</orchestrator_status>\n";

    #[test]
    fn a_status_is_no_part_of_what_a_reply_says() {
        assert_eq!(prose(DONE), "All merged.");
        assert_eq!(prose("Going on.\n<orchestrator_status>{\"sta"), "Going on.");
        assert_eq!(prose("Plain words. "), "Plain words. ");
    }

    #[test]
    fn only_a_status_at_the_end_counts() {
        let done = Status {
            state: State::Done,
            headline: "Merged".into(),
        };
        assert_eq!(status(DONE), Some(done));
        assert_eq!(status(&format!("{DONE} And more.")), None);
        assert_eq!(
            status("<orchestrator_status>{\"state\":\"lost\"}</orchestrator_status>"),
            None
        );
        assert_eq!(status("Plain words."), None);
    }
}

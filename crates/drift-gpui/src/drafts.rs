//! The draft each conversation keeps while another is open, and the prompts sent before, which Up brings back.

use std::collections::HashMap;

use drift_types::session::Part;
use drift_types::turn::Prompt;
use gpui_kit::{Context, Window};
use serde::{Deserialize, Serialize};

use crate::app::Shell;
use crate::attach::{Staged, size_label};
use crate::clock::now_ms;
use crate::comments::Comment;
use crate::i18n::t_with;

/// How many sent prompts are remembered, and the longest that is.
const REMEMBERED: usize = 100;
const LONGEST: usize = 20_000;
/// The most one request to the engine carries, its `MAX_REQUEST_BYTES`.
const LARGEST: usize = 64 * 1024 * 1024;

/// A prompt as it was sent, with the files its text mentions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub text: String,
    #[serde(default)]
    pub mentions: Vec<String>,
}

#[derive(Default)]
pub struct Draft {
    sent: Sent,
    attachments: Vec<Staged>,
    comments: Vec<Comment>,
}

pub struct Drafts {
    /// Whose draft the composer holds.
    at: String,
    kept: HashMap<String, Draft>,
    /// The sent prompt Up brought back last.
    recalled: Option<usize>,
    /// How many prompts were named.
    named: u64,
    /// By conversation, the last prompt whose sending got no answer: it may have arrived all the same.
    unanswered: HashMap<String, Prompt>,
}

impl Default for Drafts {
    fn default() -> Self {
        Self {
            at: key(None, None),
            kept: HashMap::new(),
            recalled: None,
            named: 0,
            unanswered: HashMap::new(),
        }
    }
}

impl Drafts {
    pub fn at(&self) -> &str {
        &self.at
    }

    /// Names `prompt` for the engine, by the name it had when the same prompt went unanswered, so that the engine
    /// takes it once.
    pub fn name(&mut self, session: &str, mut prompt: Prompt) -> Prompt {
        if let Some(mut before) = self.unanswered.remove(session) {
            let name = before.submission_id.take();
            if before == prompt {
                prompt.submission_id = name;
                return prompt;
            }
        }
        self.named += 1;
        prompt.submission_id = Some(format!("{session}:{}:{}", now_ms(), self.named));
        prompt
    }

    pub fn went_unanswered(&mut self, session: &str, prompt: Prompt) {
        self.unanswered.insert(session.to_string(), prompt);
    }

    pub fn forget(&mut self, session: &str) {
        self.unanswered.remove(session);
        self.kept.remove(&key(Some(session), None));
    }

    /// A new conversation takes over the draft it was started from.
    pub fn adopt(&mut self, from: &str, session: &str) {
        let to = key(Some(session), None);
        if self.at == from {
            self.at = to;
        } else if let Some(draft) = self.kept.remove(from) {
            self.kept.insert(to, draft);
        }
    }
}

/// A conversation's draft, or that of the one a workspace would start next.
fn key(session: Option<&str>, workspace: Option<&str>) -> String {
    match session {
        Some(session) => session.to_string(),
        None => format!("new:{}", workspace.unwrap_or_default()),
    }
}

/// A prompt that was not sent, in front of what was typed since.
pub fn rejoined(unsent: &str, now: &str) -> String {
    let texts = [unsent, now];
    let texts: Vec<&str> = texts.into_iter().filter(|text| !text.is_empty()).collect();
    texts.join("\n\n")
}

/// `sent` with `prompt` in front, unless it is there already.
fn remembered(mut sent: Vec<Sent>, prompt: Sent) -> Vec<Sent> {
    if !prompt.text.is_empty() && prompt.text.len() <= LONGEST && sent.first() != Some(&prompt) {
        sent.insert(0, prompt);
        sent.truncate(REMEMBERED);
    }
    sent
}

/// The prompt Up (`back`) or Down goes to from the `at`th of `count`, `Some(None)` being the empty box again; none
/// leaves the key to move the caret.
fn step(at: Option<usize>, back: bool, (text, caret): (&str, usize), count: usize) -> Option<Option<usize>> {
    let edge = caret == 0 || caret == text.len();
    match (at, back) {
        (None, true) => (text.is_empty() && count > 0).then_some(Some(0)),
        (Some(at), true) => (edge && at + 1 < count).then_some(Some(at + 1)),
        (Some(at), false) => edge.then(|| at.checked_sub(1)),
        (None, false) => None,
    }
}

impl Shell {
    /// Puts away the draft of the conversation left and brings out that of the one now open.
    pub fn switch_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let to = key(self.open_session(cx).as_deref(), self.selected_workspace.as_deref());
        if to == self.drafts.at {
            return;
        }
        self.stop_dictation(window, cx);
        self.stop_reading(cx);
        let from = std::mem::replace(&mut self.drafts.at, to);
        let left = Draft {
            sent: Sent {
                text: self.composer.read(cx).value().to_string(),
                mentions: std::mem::take(&mut self.mention.chosen),
            },
            attachments: std::mem::take(&mut self.attachments),
            comments: std::mem::take(&mut self.comments),
        };
        if !(left.sent.text.is_empty() && left.attachments.is_empty() && left.comments.is_empty()) {
            self.drafts.kept.insert(from, left);
        }
        let next = self.drafts.kept.remove(&self.drafts.at).unwrap_or_default();
        self.mention.chosen = next.sent.mentions;
        self.attachments = next.attachments;
        self.comments = next.comments;
        self.set_draft(&next.sent.text, None, window, cx);
        self.mention_edited(window, cx);
    }

    /// Takes what goes with the prompt `text` out of the composer.
    pub fn take_draft(&mut self, text: String) -> Draft {
        Draft {
            sent: Sent {
                text,
                mentions: std::mem::take(&mut self.mention.chosen),
            },
            attachments: std::mem::take(&mut self.attachments),
            comments: std::mem::take(&mut self.comments),
        }
    }

    pub fn draft_parts(&self, draft: &Draft) -> Vec<Part> {
        let text = &draft.sent.text;
        (!text.is_empty())
            .then(|| Part::Text { text: text.clone() })
            .into_iter()
            .chain(self.mention_parts(&draft.sent))
            .chain(draft.attachments.iter().map(Staged::part))
            .chain(Self::comment_part(&draft.comments))
            .collect()
    }

    /// Puts a prompt that was not sent back in the composer of its conversation, before what was typed since.
    pub fn give_back(&mut self, session: &str, unsent: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.drafts.at == session;
        let (mentions, attachments, comments) = match here {
            true => (&mut self.mention.chosen, &mut self.attachments, &mut self.comments),
            false => {
                let kept = self.drafts.kept.entry(session.to_string()).or_default();
                (&mut kept.sent.mentions, &mut kept.attachments, &mut kept.comments)
            }
        };
        mentions.extend(unsent.sent.mentions);
        attachments.splice(0..0, unsent.attachments);
        comments.splice(0..0, unsent.comments);
        self.edit_draft(session, |now| rejoined(&unsent.sent.text, now), window, cx);
    }

    /// Why the prompt in the composer is more than one request carries.
    pub fn too_large(&self, text: &str) -> Option<String> {
        let size = text.len() + self.attachments.iter().map(Staged::weight).sum::<usize>();
        (size > LARGEST).then(|| {
            let (size, limit) = (size_label(size), size_label(LARGEST));
            t_with("drift.prompt.tooLarge", &[("size", &size), ("limit", &limit)])
        })
    }

    /// Changes the text of the draft `key` names, whether or not its conversation is the one open.
    pub fn edit_draft(
        &mut self,
        key: &str,
        change: impl FnOnce(&str) -> String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drafts.at == key {
            let text = change(&self.composer.read(cx).value());
            return self.set_draft(&text, None, window, cx);
        }
        let draft = self.drafts.kept.entry(key.to_string()).or_default();
        draft.sent.text = change(&draft.sent.text);
    }

    pub fn remember_sent(&mut self, text: &str) {
        let sent = Sent {
            text: text.to_string(),
            mentions: self.mention.chosen.clone(),
        };
        self.drafts.recalled = None;
        self.prefs
            .update(|prefs| prefs.sent = remembered(std::mem::take(&mut prefs.sent), sent));
    }

    /// Up in an empty composer brings back the last prompt sent, and again the one before; Down goes forward.
    pub fn recall_sent(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.writable(cx) {
            return false;
        }
        let composer = self.composer.read(cx);
        let (text, caret) = (composer.value().to_string(), composer.cursor());
        let sent = &self.prefs.sent;
        let at = self
            .drafts
            .recalled
            .filter(|&at| sent.get(at).is_some_and(|sent| sent.text == text));
        let Some(next) = step(at, back, (&text, caret), sent.len()) else {
            return false;
        };
        let found = next.map(|at| sent[at].clone()).unwrap_or_default();
        self.drafts.recalled = next;
        self.mention.chosen = found.mentions;
        self.set_draft(&found.text, back.then_some(0), window, cx);
        self.slash.dismissed = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(text: &str) -> Sent {
        Sent {
            text: text.into(),
            mentions: Vec::new(),
        }
    }

    #[test]
    fn up_and_down_walk_the_prompts_sent_and_leave_the_caret_its_own_keys() {
        assert_eq!(step(None, true, ("", 0), 2), Some(Some(0)));
        assert_eq!(step(None, true, ("", 0), 0), None);
        assert_eq!(step(None, true, ("typed", 0), 2), None);
        assert_eq!(step(None, false, ("", 0), 2), None);
        assert_eq!(step(Some(0), true, ("two", 0), 2), Some(Some(1)));
        assert_eq!(step(Some(0), true, ("two", 1), 2), None);
        assert_eq!(step(Some(1), true, ("one", 3), 2), None);
        assert_eq!(step(Some(1), false, ("one", 0), 2), Some(Some(0)));
        assert_eq!(step(Some(0), false, ("two", 3), 2), Some(None));
    }

    #[test]
    fn a_prompt_sent_twice_in_a_row_is_remembered_once() {
        let list = remembered(vec![sent("one")], sent("one"));
        let list = remembered(list, sent(""));
        let list = remembered(list, sent(&"x".repeat(LONGEST + 1)));
        assert_eq!(remembered(list, sent("two")), [sent("two"), sent("one")]);
        let full = (0..REMEMBERED).map(|n| sent(&n.to_string())).collect();
        assert_eq!(remembered(full, sent("new")).len(), REMEMBERED);
    }

    #[test]
    fn a_prompt_with_no_answer_is_sent_again_under_the_same_name() {
        let mut drafts = Drafts::default();
        let prompt = |text: &str| Prompt {
            parts: vec![Part::Text { text: text.into() }],
            ..Default::default()
        };
        let first = drafts.name("s", prompt("one"));
        drafts.went_unanswered("s", first.clone());
        assert_eq!(drafts.name("s", prompt("one")), first);
        assert_ne!(drafts.name("s", prompt("one")).submission_id, first.submission_id);
        drafts.went_unanswered("s", first.clone());
        assert_ne!(drafts.name("s", prompt("two")).submission_id, first.submission_id);
    }

    #[test]
    fn a_prompt_not_sent_goes_before_what_was_typed_since() {
        assert_eq!(rejoined("sent", ""), "sent");
        assert_eq!(rejoined("", "typed"), "typed");
        assert_eq!(rejoined("sent", "typed"), "sent\n\ntyped");
    }

    #[test]
    fn a_new_conversation_takes_over_the_draft_it_was_started_from() {
        let mut drafts = Drafts {
            at: key(None, Some("w")),
            ..Drafts::default()
        };
        drafts.adopt("new:w", "s1");
        assert_eq!(drafts.at(), "s1");

        drafts.kept.insert("new:w".into(), Draft::default());
        drafts.adopt("new:w", "s2");
        assert_eq!(drafts.at(), "s1");
        assert!(drafts.kept.contains_key("s2") && !drafts.kept.contains_key("new:w"));
        drafts.forget("s2");
        assert!(drafts.kept.is_empty());
    }
}

//! How full the open conversation's context is, from its newest reply's usage since the last summary, and a rough
//! split of what fills it.

use drift_types::catalog::Model;
use drift_types::session::{MessageWithParts, ModelRef, Part, Role, ToolStatus, Usage};

use super::Transcript;

/// Rough characters per token, as the web app and upstream's context tab estimate.
const CHARS_PER_TOKEN: u64 = 4;
/// Upstream's allowance per tool-call argument, since inputs are not serialized again here.
const CHARS_PER_ARGUMENT: u64 = 16;

#[derive(Clone)]
pub struct Fill {
    pub count: u64,
    pub window: u64,
    pub percent: u64,
    pub until_compaction: u64,
    /// What the loaded messages cost; the engine keeps cost per message.
    pub cost: f64,
    pub cache_miss: Option<String>,
}

#[derive(Clone, Copy)]
pub enum Share {
    System,
    User,
    Assistant,
    Tool,
}

fn tokens(usage: &Usage) -> u64 {
    usage.input + usage.output + usage.cache_read + usage.cache_write
}

/// The messages the model still sees: from the newest summary on.
fn live(messages: &[MessageWithParts]) -> &[MessageWithParts] {
    let start = messages.iter().rposition(|message| message.info.summary).unwrap_or(0);
    &messages[start..]
}

/// What filled the context when it was counted last, for so many messages and tokens.
pub struct Counted {
    messages: usize,
    total: u64,
    shares: Vec<(Share, u64)>,
}

impl Transcript {
    /// `None` until a reply since the last summary reports its usage, or when no window is known.
    pub fn fill<'a>(&self, model: impl Fn(&ModelRef) -> Option<&'a Model>) -> Option<Fill> {
        let live = live(&self.messages);
        let last = live
            .iter()
            .rev()
            .find(|message| message.info.role == Role::Assistant && tokens(&message.info.usage) > 0)?;
        let count = tokens(&last.info.usage);
        let model = last.info.model.as_ref().and_then(model)?;
        let window = model.limit.context;
        if window == 0 {
            return None;
        }
        let cache_miss = live.iter().rev().find_map(|message| {
            message
                .info
                .cache_miss
                .clone()
                .filter(|_| message.info.role == Role::Assistant)
        });
        Some(Fill {
            count,
            window,
            percent: (count * 100 / window).min(100),
            until_compaction: model.compaction_point().saturating_sub(count),
            cost: self.messages.iter().map(|message| message.info.cost).sum(),
            cache_miss,
        })
    }

    /// The account that sent the latest reply from `provider`.
    pub fn last_account(&self, provider: &str) -> Option<&str> {
        self.messages.iter().rev().find_map(|message| {
            let info = &message.info;
            let from =
                info.role == Role::Assistant && info.model.as_ref().is_some_and(|model| model.provider == provider);
            from.then_some(info.account.as_deref()).flatten()
        })
    }

    /// What fills `total` tokens: the transcript's own share estimated from its characters, the rest the system
    /// prompt and tool schemas. Counted again only for a new total or message: it reads the whole conversation.
    pub fn shares(&self, total: u64) -> Vec<(Share, u64)> {
        let messages = self.messages.len();
        let mut kept = self.shares.borrow_mut();
        let counted = kept
            .take()
            .filter(|counted| (counted.messages, counted.total) == (messages, total))
            .unwrap_or_else(|| Counted {
                messages,
                total,
                shares: self.count_shares(total),
            });
        kept.insert(counted).shares.clone()
    }

    fn count_shares(&self, total: u64) -> Vec<(Share, u64)> {
        let (mut user, mut assistant, mut tool) = (0, 0, 0);
        for message in live(&self.messages) {
            for row in &message.parts {
                match message.info.role {
                    Role::User => user += user_chars(&row.part),
                    Role::Assistant => {
                        let (said, called) = assistant_chars(&row.part);
                        assistant += said;
                        tool += called;
                    }
                }
            }
        }
        let estimate = |chars: u64| chars.div_ceil(CHARS_PER_TOKEN);
        let (user, assistant, tool) = (estimate(user), estimate(assistant), estimate(tool));
        let sum = user + assistant + tool;
        let scale = |tokens: u64| match sum > total {
            true => tokens * total / sum,
            false => tokens,
        };
        let (user, assistant, tool) = (scale(user), scale(assistant), scale(tool));
        let system = total.saturating_sub(user + assistant + tool);
        [
            (Share::System, system),
            (Share::User, user),
            (Share::Assistant, assistant),
            (Share::Tool, tool),
        ]
        .into_iter()
        .filter(|(_, tokens)| *tokens > 0)
        .collect()
    }
}

fn length(text: &str) -> u64 {
    text.chars().count() as u64
}

fn user_chars(part: &Part) -> u64 {
    match part {
        Part::Text { text } | Part::Nudge { text } => length(text),
        Part::Clarification { items, .. } => items
            .iter()
            .map(|item| length(&item.question) + item.answers.iter().map(|answer| length(answer)).sum::<u64>())
            .sum(),
        Part::TaskResult {
            description,
            outcome,
            text,
            ..
        } => length(description) + length(outcome) + length(text) + 24,
        Part::File { path: Some(path), .. } => length(path) + 1,
        _ => 0,
    }
}

/// A reply part's characters: what the model said, and what its calls put in.
fn assistant_chars(part: &Part) -> (u64, u64) {
    match part {
        Part::Text { text } | Part::Nudge { text } | Part::Reasoning { text, .. } => (length(text), 0),
        Part::ToolCall {
            input, status, output, ..
        } => {
            let arguments = input.as_object().map_or(1, |fields| fields.len()) as u64 * CHARS_PER_ARGUMENT;
            let output = match status {
                ToolStatus::Done => output.as_deref().map_or(0, length),
                ToolStatus::Error | ToolStatus::Denied => output.as_deref().map_or(6, length),
                ToolStatus::Pending | ToolStatus::Running => 0,
            };
            (0, arguments + output)
        }
        _ => (0, 0),
    }
}

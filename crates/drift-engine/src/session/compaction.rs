//! Compaction: when a conversation outgrows its context, a summary stands in for its older history.
//! Nothing is deleted; the transcript keeps every message and the request view skips what was summarised.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::convert;
use super::oneshot::{Action, Answer, Failure, Fallback, OneShot, Resolved};
use super::turn::Plan;
use super::turn::TurnError;
use super::types::{Message, MessageStatus, MessageWithParts, ModelRef, Part, Role, Session};
use crate::Engine;
use crate::event::Event;
use crate::id;
use crate::llm::catalog::Model;
use crate::llm::{self, Block, ChatMessage};
pub use drift_types::session::compaction::{CompactAt, ModelChoice};

/// The recent history kept verbatim: at most this many turns, within [`tail_budget`] estimated tokens.
const TAIL_TURNS: usize = 2;
/// The tail budget is a quarter of the model's compaction point, clamped to these bounds.
/// The minimum stops a small local model from compacting again on the next step.
/// opencode caps the tail at 8k tokens; Drift keeps its earlier 15k cap for large windows.
const TAIL_MIN_TOKENS: u64 = 2_000;
const TAIL_MAX_TOKENS: u64 = 15_000;
/// About what one returned image costs once a provider scales it down.
const RETURNED_IMAGE_TOKENS: usize = 1_600;
/// What the system prompt and tools take before a provider has counted them; tools from many MCP servers fit in it.
const OPENING_TOKENS: u64 = 40_000;
/// Character limit for each tool result in a summary request; images and PDFs are replaced by a mention.
const SUMMARY_TOOL_CHARS: usize = 2_000;
/// A message's text past this is cut for the summary too: a pasted log could otherwise refuse every summary.
const SUMMARY_TEXT_CHARS: usize = 40_000;
const SUMMARY_MAX_TOKENS: u32 = 8_192;
const CACHE_WARM_MS: i64 = 5 * 60 * 1000;
const SUMMARY_TIMEOUT: Duration = Duration::from_secs(300);
/// Retries for an overlong summary request, each dropping the oldest fifth of its turns.
const TRIM_ATTEMPTS: usize = 3;
/// Automatic compaction stops for a session after this many failures in a row.
pub(super) const MAX_AUTO_FAILURES: u32 = 3;
pub const AUTO_COMPACT_KEY: &str = "autoCompact";
pub const COMPACT_AT_KEY: &str = "compactAt";
/// Per-model compaction points the user set, by `provider/model`, in tokens.
pub const MODEL_COMPACT_KEY: &str = "modelCompact";
/// Where `Auto` compacts a model with a larger window: past it, every step rereads far more than the work needs.
const AUTO_COMPACT_TOKENS: u64 = 400_000;
/// The earliest point the user may set; below it, compaction comes too often to pay for itself.
pub const MIN_COMPACT_TOKENS: u64 = 100_000;

/// What a provider's requests cost the user: a price per token, or nothing past the subscription they signed in with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Billing {
    Tokens,
    Plan,
}

/// The user's compaction settings as they are now.
pub struct Points {
    at: CompactAt,
    chosen: BTreeMap<String, u64>,
}

impl Points {
    /// Where `model`, listed by `provider` under `key`, compacts: at the user's own size for it, else the setting's.
    pub fn of(&self, provider: &str, key: &str, billing: Billing, model: &Model) -> u64 {
        let own = self
            .chosen
            .get(&format!("{provider}/{key}"))
            .and_then(|tokens| chosen_cap(model, *tokens));
        let window = model.own_compaction_point();

        match own.unwrap_or_else(|| cap(self.at, billing, model)) {
            0 => window,
            point => point.min(window),
        }
    }
}

/// The point this setting compacts `model` at, when that is below the window's own; 0 for none.
pub fn cap(at: CompactAt, billing: Billing, model: &Model) -> u64 {
    match at {
        CompactAt::Auto => auto_cap(billing, model),
        CompactAt::Later => 0,
        CompactAt::Earlier => (auto_cap(billing, model).min(model.own_compaction_point()) / 2).max(MIN_COMPACT_TOKENS),
    }
}

/// The point a model compacts at with the user's own size for it, kept between [`MIN_COMPACT_TOKENS`] and the
/// window's own point; `None` when the size cannot apply.
pub fn chosen_cap(model: &Model, tokens: u64) -> Option<u64> {
    let own = model.own_compaction_point();
    (own > MIN_COMPACT_TOKENS).then(|| tokens.clamp(MIN_COMPACT_TOKENS, own))
}

fn auto_cap(billing: Billing, model: &Model) -> u64 {
    if billing == Billing::Plan {
        return AUTO_COMPACT_TOKENS;
    }

    let reprices_at = model
        .cost
        .tiers
        .iter()
        .map(|tier| tier.above.saturating_sub(crate::llm::catalog::INPUT_RESERVE))
        .filter(|point| *point >= MIN_COMPACT_TOKENS)
        .min();

    reprices_at.map_or(AUTO_COMPACT_TOKENS, |point| point.min(AUTO_COMPACT_TOKENS))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trigger {
    Manual,
    /// The last request left too little room for a reply.
    Auto,
    /// The provider rejected a request as too long.
    Overflow,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum CompactionError {
    #[error("{0}")]
    Turn(#[from] TurnError),
    #[error("{0}")]
    Store(#[from] rusqlite::Error),
    #[error("the conversation could not be read")]
    Unreadable,
    #[error("there is nothing to compact yet")]
    Empty,
    #[error("aborted")]
    Aborted,
    #[error("the summary was not saved ({0})")]
    Unsaved(rusqlite::Error),
    #[error("{0}")]
    Request(String),
    #[error("the conversation is too long to summarise")]
    TooLong,
}

struct SummaryInput<'a> {
    session_id: &'a str,
    action: &'a Action,
    instructions: &'a str,
    window: &'a [MessageWithParts],
    trigger: Trigger,
    previous: Option<&'a str>,
    head: &'a [&'a MessageWithParts],
}

/// What the model sees: the latest finished summary, then the messages it kept and everything after.
pub(super) struct View<'a> {
    pub summary: Option<String>,
    /// When the summary was written, and the message it is.
    pub summary_at: Option<i64>,
    pub summary_id: Option<String>,
    /// The original prompt of a turn split by the tail, sent verbatim beside its summary.
    request: Option<&'a MessageWithParts>,
    pub messages: Vec<&'a MessageWithParts>,
}

pub(super) fn view(transcript: &[MessageWithParts]) -> View<'_> {
    // An empty summary replaces nothing, so the previous view stays in effect.
    let latest = transcript.iter().rposition(|message| {
        message.info.summary && message.info.status == MessageStatus::Done && !text_of(message).trim().is_empty()
    });
    let Some(index) = latest else {
        return View {
            summary: None,
            summary_at: None,
            summary_id: None,
            request: None,
            messages: transcript.iter().filter(|message| !is_marker(message)).collect(),
        };
    };

    let tail_from = transcript[..index].iter().rev().find_map(boundary).flatten();
    let messages: Vec<&MessageWithParts> = transcript
        .iter()
        .enumerate()
        .filter(|(position, message)| {
            !is_marker(message)
                && tail_from
                    .as_ref()
                    .map_or(*position > index, |tail| message.info.id >= *tail)
        })
        .map(|(_, message)| message)
        .collect();

    let request = messages
        .first()
        .filter(|first| first.info.role == Role::Assistant)
        .and_then(|first| {
            let prompt = transcript.iter().rev().find(|message| {
                message.info.id < first.info.id && message.info.role == Role::User && !is_marker(message)
            })?;
            Some(prompt).filter(|prompt| !text_of(prompt).trim().is_empty())
        });

    View {
        summary: Some(text_of(&transcript[index])),
        summary_at: Some(transcript[index].info.created_at),
        summary_id: Some(transcript[index].info.id.clone()),
        request,
        messages,
    }
}

/// The immutable prefix for this turn, until another summary or a different model budget.
pub(super) struct Recall {
    summary: String,
    budget: usize,
    text: Option<String>,
}

impl Engine {
    pub(super) fn recall_prompts(&self, view: &View<'_>, plan: &Plan) -> Option<String> {
        let summary = view.summary_id.as_deref()?;
        let budget = (plan.model.compaction_point() / 4).min(48_000) as usize;
        if budget < 1024 {
            return None;
        }
        let mut cache = plan.recall.lock().unwrap();
        if let Some(saved) = &*cache
            && saved.summary == summary
            && saved.budget == budget
        {
            return saved.text.clone();
        }
        let first = view.request.or_else(|| view.messages.first().copied());
        let before = first.map_or(summary, |message| message.info.id.as_str().min(summary));
        let session = &plan.session;
        let since = session.branch_cutoff.as_ref().map_or(0, |_| session.created_at);
        let parts = self.store.earlier_prompts(&session.id, before, since, budget).ok()?;
        let prompts = parts.into_iter().filter_map(|part| match part {
            Part::Text { text } => Some(text),
            Part::Clarification { request_id, items } => Some(convert::clarification_text(&request_id, &items)),
            _ => None,
        });
        let text = recalled(prompts, budget);
        *cache = Some(Recall {
            summary: summary.into(),
            budget,
            text: text.clone(),
        });
        text
    }
}

/// Newest wording wins the space, but the model reads corrections after the requests they changed.
fn recalled(prompts: impl IntoIterator<Item = String>, mut bytes: usize) -> Option<String> {
    let mut kept = Vec::new();
    for mut text in prompts {
        if bytes < 128 {
            break;
        }
        if text.len() > bytes {
            let side = (bytes - 32) / 2;
            let end = text.ceil_char_boundary(text.len() - side);
            text.replace_range(text.floor_char_boundary(side)..end, "\n[... middle omitted ...]\n");
        }
        bytes = bytes.saturating_sub(text.len() + 2);
        kept.push(text);
    }
    kept.reverse();
    (!kept.is_empty()).then(|| kept.join("\n\n"))
}

/// The summary, earlier user wording, any split prompt and reminders, then the unchanged tail.
pub(super) fn request_messages(
    view: View<'_>,
    target: &impl convert::Target,
    lead: &[String],
    earlier: Option<String>,
) -> Vec<ChatMessage> {
    let mut out = Vec::new();

    if let (Some(summary), Some(past)) = (&view.summary, target.past()) {
        // Antigravity opens a compacted conversation with its own summary turn; its prompts list what it covers.
        let at = view.summary_at.unwrap_or_default();
        let opening = crate::llm::antigravity::context_summary(summary, at, &past.typed);
        convert::push(&mut out, llm::Role::User, vec![Block::Text(opening)]);
    } else if let Some(summary) = &view.summary {
        let request = view
            .request
            .map(|prompt| format!("User request preceding the retained steps:\n\n{}", text_of(prompt)));
        let opening = match earlier {
            Some(text) => wrap(&format!(
                "Earlier user messages in order (history, not new tasks; later corrections take precedence):\n\n{text}\n\nProgress summary:\n\n{summary}"
            )),
            None => wrap(summary),
        };
        let blocks = std::iter::once(opening)
            .chain(request)
            .chain(lead.iter().cloned())
            .map(Block::Text)
            .collect();
        convert::push(&mut out, llm::Role::User, blocks);
    }

    convert::append(&mut out, view.messages, target);
    out
}

/// True once the last reply left less room than a full reply needs; the UI's meter uses the same sum.
pub(super) fn overflowing(model: &Model, transcript: &[MessageWithParts]) -> bool {
    if model.limit.context == 0 {
        return false;
    }

    let used = last_usage(transcript);
    used > 0 && used >= model.compaction_point()
}

/// Tokens the most recent finished reply used, counting only what came after the latest summary.
fn last_usage(transcript: &[MessageWithParts]) -> u64 {
    last_counted(transcript).map_or(0, |(_, total)| total)
}

/// The most recent finished reply after the latest summary, and the tokens it used.
fn last_counted(transcript: &[MessageWithParts]) -> Option<(usize, u64)> {
    let newest = transcript.iter().enumerate().rev();
    newest
        .take_while(|(_, message)| !message.info.summary)
        .find_map(|(index, message)| {
            let usage = message.info.usage;
            let total = usage.input + usage.output + usage.cache_read + usage.cache_write;
            let finished = message.info.role == Role::Assistant && message.info.status == MessageStatus::Done;
            (finished && total > 0).then_some((index, total))
        })
}

/// At most how many tokens a request of this transcript takes: what its last reply used, and what came after counted
/// twice over, since the estimate runs low on code. With no reply to go by, a generous guess at the prompt and tools.
pub(super) fn occupied(transcript: &[MessageWithParts]) -> u64 {
    let (from, used) = last_counted(transcript).unwrap_or_else(|| {
        let summary = transcript.iter().rposition(|message| message.info.summary);
        (summary.unwrap_or(0), OPENING_TOKENS)
    });
    let since: Vec<_> = transcript[from..].iter().collect();
    used.saturating_add((estimate(&since) as u64).saturating_mul(2))
}

impl Engine {
    pub fn auto_compact(&self) -> bool {
        self.store.setting(AUTO_COMPACT_KEY).ok().flatten().unwrap_or(true)
    }

    pub fn compact_at(&self) -> CompactAt {
        self.store.setting(COMPACT_AT_KEY).ok().flatten().unwrap_or_default()
    }

    pub fn compaction_points(&self) -> Points {
        Points {
            at: self.compact_at(),
            chosen: self.model_compact(),
        }
    }

    /// The compaction points the user set for single models, by `provider/model`.
    pub fn model_compact(&self) -> BTreeMap<String, u64> {
        self.store.setting(MODEL_COMPACT_KEY).ok().flatten().unwrap_or_default()
    }

    /// Compacts an idle session as its own job, so prompts wait for it and Stop cancels it, on the model the user
    /// picked for it. An undo still pending is committed first, as sending a prompt would: the rolled-back
    /// messages go and the summary covers what is visible.
    pub fn start_compaction(self: &Arc<Self>, session_id: &str, choice: ModelChoice) -> Result<(), TurnError> {
        let abort = CancellationToken::new();
        if !self.turns.claim(session_id, &abort) {
            return Err(TurnError::Busy);
        }

        let session = match self.store.session(session_id) {
            Ok(Some(session)) => session,
            Ok(None) => return self.refuse_compaction(session_id, TurnError::NoSession),
            Err(error) => return self.refuse_compaction(session_id, error.into()),
        };
        if session.revert.is_some()
            && let Err(error) = self.commit_revert(session_id)
        {
            return self.refuse_compaction(session_id, error.into());
        }

        let engine = self.clone();
        let id = session_id.to_string();
        self.spawn_job(session_id, async move {
            let _ = engine.compact(&id, Trigger::Manual, &choice, &abort).await;
        });

        Ok(())
    }

    fn commit_revert(&self, session_id: &str) -> rusqlite::Result<()> {
        let (discarded, session) = self.store.commit_revert(session_id)?;
        for message_id in discarded {
            self.hub.publish(Event::MessageRemoved {
                session_id: session_id.into(),
                message_id,
            });
        }
        if let Some(session) = session {
            self.hub.publish(Event::SessionUpdated { session });
        }

        Ok(())
    }

    fn refuse_compaction(&self, session_id: &str, error: TurnError) -> Result<(), TurnError> {
        self.turns.release(session_id);
        Err(error)
    }

    /// Whether the turn should compact before its next request, by the settings as they are now rather than when it
    /// started; three automatic failures in a row stop it.
    pub(super) fn wants_compaction(&self, plan: &Plan, transcript: &[MessageWithParts]) -> bool {
        if !self.auto_compact() || self.compaction_keeps_failing(&plan.session.id) {
            return false;
        }

        let ModelRef { provider, model: key } = &plan.model_ref;
        let env = plan.catalog.providers.get(provider).map_or(&[][..], |info| &info.env);
        let mut model = plan.model.clone();
        model.limit.compact = self
            .compaction_points()
            .of(provider, key, self.billing(provider, env), &model);
        overflowing(&model, transcript)
    }

    /// Three automatic compactions in a row failed; each one sends the whole conversation, so no more are tried
    /// until one the user asks for succeeds.
    pub(super) fn compaction_keeps_failing(&self, session_id: &str) -> bool {
        let failures = self
            .turns
            .compaction_failures
            .lock()
            .unwrap()
            .get(session_id)
            .copied()
            .unwrap_or(0);

        failures >= MAX_AUTO_FAILURES
    }

    /// Writes a boundary and a summary of everything before the recent turns.
    /// The summary message records failure or abort; the caller decides what that means for the turn.
    pub(super) async fn compact(
        self: &Arc<Self>,
        session_id: &str,
        trigger: Trigger,
        choice: &ModelChoice,
        abort: &CancellationToken,
    ) -> Result<(), CompactionError> {
        let result = self.compact_once(session_id, trigger, choice, abort).await;
        if result.is_ok() {
            self.turns.files_for(&self.store, session_id).forget_shown();
            self.turns.forget_checked(session_id);
            // A summary rewrites the history: the cache starts over and so does the instruction baseline.
            self.turns.cache_watch.forget(session_id);
            let _ = self.store.clear_instructions(session_id);
        }

        let mut failures = self.turns.compaction_failures.lock().unwrap();
        match (&result, trigger) {
            (Ok(()), _) => {
                failures.remove(session_id);
            }
            (Err(_), Trigger::Manual) | (Err(CompactionError::Aborted), _) => {}
            (Err(_), _) => *failures.entry(session_id.into()).or_default() += 1,
        }

        result
    }

    async fn compact_once(
        &self,
        session_id: &str,
        trigger: Trigger,
        choice: &ModelChoice,
        abort: &CancellationToken,
    ) -> Result<(), CompactionError> {
        let action = self
            .action_model(session_id, "compaction", Fallback::Conversation, choice)
            .await?;
        let session = self.store.session(session_id).ok().flatten();
        let instructions = self.compaction_instructions(&action, session.as_ref()).await;

        // Only the current view is summarised again; history the last summary covered is not loaded.
        let transcript = self.request_window(session_id).ok_or(CompactionError::Unreadable)?;
        let view = view(&transcript);
        // Antigravity's own compaction keeps nothing verbatim; its summary covers the whole conversation.
        let antigravity = action.conversation.profile == llm::catalog::ToolProfile::Antigravity;
        let tail = tail_start(&view.messages, tail_budget(&action.conversation)).filter(|_| !antigravity);
        let head = &view.messages[..tail.unwrap_or(view.messages.len())];
        if head.is_empty() && view.summary.is_none() {
            return Err(CompactionError::Empty);
        }

        let tail_from = tail.map(|index| view.messages[index].info.id.clone());
        let mut summary = self.open_compaction(session_id, &action.resolved.model_ref, trigger, tail_from)?;
        let previous = previous_summary(&view);
        let mut spent = Spent::default();
        let input = SummaryInput {
            session_id,
            action: &action,
            instructions: &instructions,
            window: &transcript,
            trigger,
            previous: previous.as_deref(),
            head,
        };
        let mut outcome = tokio::select! {
            outcome = self.summarise(&input, &mut spent) => outcome,
            () = abort.cancelled() => Err(CompactionError::Aborted),
        };
        if !antigravity && let Ok(text) = &mut outcome {
            self.note_open_work(session_id, text, &action.conversation);
        }

        // Every attempt is charged like a reply, including attempts that came back unusable.
        summary.usage = spent.usage;
        summary.cost = spent.cost;
        let closed = self.close_compaction(&mut summary, outcome, abort.is_cancelled());

        if let Some(session) = session.filter(|_| closed.is_ok() && !self.hooks.is_empty()) {
            self.hooks
                .session(&crate::hook::session_event(
                    self,
                    &session,
                    crate::hook::SessionKind::Compacted,
                ))
                .await;
        }

        closed
    }

    fn note_open_work(&self, session_id: &str, text: &mut String, model: &Model) {
        use super::types::TodoStatus;

        let mut left = (model.compaction_point() / 32).min(2048) as usize;
        if left < 256 || text.trim().is_empty() {
            return;
        }
        let mut notes = String::new();
        let mut note = |label: &str, description: &str| {
            let room = left.saturating_sub(label.len() + 8).min(240);
            if room < 32 {
                return;
            }
            let end = description.floor_char_boundary(room);
            let more = if end < description.len() { "..." } else { "" };
            let line = format!("\n- {label}: {}{more}", &description[..end]);
            left = left.saturating_sub(line.len());
            notes.push_str(&line);
        };
        let todos = self.store.todos(session_id).unwrap_or_default();
        for todo in todos.iter().filter(|todo| todo.status == TodoStatus::InProgress) {
            note("In progress", &todo.content);
        }
        for (id, state, description) in self.store.background_work(session_id).unwrap_or_default() {
            note(&format!("Worker {id} ({state}, result not delivered)"), &description);
        }
        for handle in self
            .processes
            .of(session_id)
            .iter()
            .filter(|handle| handle.exit().is_none())
        {
            note(&format!("Running process {}", handle.id), &handle.description);
        }
        for todo in todos.iter().filter(|todo| todo.status == TodoStatus::Pending) {
            note("Pending", &todo.content);
        }
        if !notes.is_empty() {
            text.push_str("\n\nOpen work at compaction (later updates and user instructions take precedence):");
            text.push_str(&notes);
        }
    }

    /// The compaction agent's prompt, followed by any instructions plugins add for this session.
    async fn compaction_instructions(&self, action: &Action, session: Option<&Session>) -> String {
        let mut instructions = action
            .config
            .agent("compaction")
            .map(|agent| agent.prompt.clone())
            .unwrap_or_default();
        let Some(session) = session.filter(|_| !self.hooks.is_empty()) else {
            return instructions;
        };

        let event = crate::hook::CompactionEvent {
            session_id: session.id.clone(),
            workspace: action.workspace.to_string_lossy().into_owned(),
            agent: session.agent.clone(),
        };
        for extra in self.hooks.compaction(&event).await {
            instructions.push_str("\n\n");
            instructions.push_str(&extra);
        }

        instructions
    }

    /// The boundary the UI draws and the streaming summary message it fills.
    fn open_compaction(
        &self,
        session_id: &str,
        model: &ModelRef,
        trigger: Trigger,
        tail_from: Option<String>,
    ) -> rusqlite::Result<Message> {
        let boundary = self.store.create_message(session_id, Role::User, Some(model))?;
        self.hub.publish(Event::MessageCreated {
            message: boundary.clone(),
        });

        let part = self.store.add_part(
            &boundary.id,
            session_id,
            Part::Compaction {
                auto: trigger != Trigger::Manual,
                tail_from,
            },
        )?;
        self.hub.publish(Event::PartCreated { part });

        let summary = self.store.create_summary_message(session_id, model)?;
        self.hub.publish(Event::MessageCreated {
            message: summary.clone(),
        });

        Ok(summary)
    }

    /// Publishes a finished summary only after its text and state are stored together.
    /// Otherwise the summary is marked failed, the previous view stays in use, and the error is returned.
    fn close_compaction(
        &self,
        summary: &mut Message,
        outcome: Result<String, CompactionError>,
        aborted: bool,
    ) -> Result<(), CompactionError> {
        summary.finished_at = Some(id::now_ms());
        let stored = outcome.and_then(|text| {
            summary.status = MessageStatus::Done;
            self.store
                .complete_summary(summary, text.trim())
                .map_err(CompactionError::Unsaved)
        });
        let error = match stored {
            Ok(part) => {
                self.hub.publish(Event::PartCreated { part });
                self.hub.publish(Event::MessageUpdated {
                    message: summary.clone(),
                });
                return Ok(());
            }
            Err(error) => error,
        };

        summary.status = if aborted {
            MessageStatus::Aborted
        } else {
            MessageStatus::Error
        };
        summary.error = Some(error.to_string());
        let _ = self.store.save_message(summary);
        self.hub.publish(Event::MessageUpdated {
            message: summary.clone(),
        });

        Err(error)
    }

    /// Prefers the conversation's next request, with the instructions appended, while its model's cache is warm.
    /// That reads the whole history at the cached price.
    /// Otherwise, or when that reply is unusable or too long, summarises the history before the tail leanly.
    async fn summarise(&self, input: &SummaryInput<'_>, spent: &mut Spent) -> Result<String, CompactionError> {
        let mut moved = None;
        // Antigravity's model summarises from its own conversation with Antigravity's instructions, as its
        // `checkpoint` does, warm cache or not.
        let antigravity = input
            .action
            .own
            .as_ref()
            .is_some_and(|plan| plan.model.profile == llm::catalog::ToolProfile::Antigravity);
        let instructions = match (antigravity, input.trigger) {
            (true, Trigger::Manual) => crate::llm::antigravity::checkpoint_prompt(true),
            (true, _) => crate::llm::antigravity::checkpoint_prompt(false),
            (false, _) => input.instructions.to_string(),
        };
        if let Some(plan) = input
            .action
            .own
            .as_ref()
            .filter(|_| input.trigger != Trigger::Overflow && (antigravity || warm(input.window)))
        {
            match self
                .summarise_cached(input.session_id, plan, &instructions, input.window.to_vec())
                .await
            {
                Ok(answer) => return Ok(spent.take(&plan.model, answer)),
                Err(failure) => {
                    spent.add(&plan.model, failure.usage());
                    if !failure.retry_another_way() {
                        return Err(CompactionError::Request(failure.message()));
                    }
                    moved = self
                        .leave_refusing_account_for(input.session_id, &input.action.resolved, &failure)
                        .await;
                }
            }
        }

        self.summarise_lean(input, moved, spent).await
    }

    /// Sends exactly the request the turn's next step would, with the instructions as the last user message.
    /// Frame, reasoning and tool choice stay identical because providers key their prompt cache on them.
    async fn summarise_cached(
        &self,
        session_id: &str,
        plan: &Plan,
        instructions: &str,
        window: Vec<MessageWithParts>,
    ) -> Result<Answer, Failure> {
        let started = self
            .turns
            .began(session_id)
            .or_else(|| self.store.newest_prompt(session_id).ok().flatten());
        let (mut request, _) = self.step_request(plan, window, started.as_deref(), None);
        convert::push(
            &mut request.messages,
            llm::Role::User,
            vec![Block::Text(instructions.into())],
        );

        self.send(
            &plan.provider,
            &plan.credential,
            &request,
            super::oneshot::SendOptions {
                timeout: SUMMARY_TIMEOUT,
                shown_in: Some(session_id),
            },
        )
        .await
    }

    /// Summarises the history before the tail without a system prompt, files mentioned and tool results cut.
    /// When that request is too long, drops the oldest turns and asks again. `moved` is the account a refusal
    /// already moved the summary to, if any.
    async fn summarise_lean(
        &self,
        input: &SummaryInput<'_>,
        mut moved: Option<Resolved>,
        spent: &mut Spent,
    ) -> Result<String, CompactionError> {
        let mut starts = turn_starts(input.head);
        if !input.head.is_empty() && starts.first() != Some(&0) {
            starts.insert(0, 0);
        }
        let mut dropped = 0;

        for attempt in 0..=TRIM_ATTEMPTS {
            let from = starts.get(dropped).copied().unwrap_or(input.head.len());
            let messages = self.lean_messages(input, from, dropped > 0);
            let failure = match self.ask_lean(input, messages, &mut moved, spent).await {
                Ok(text) => return Ok(text),
                Err(failure) => failure,
            };

            let error = failure.message();
            dropped += (starts.len() / 5).max(1);
            // A summary must see at least one turn of the history it replaces.
            if attempt == TRIM_ATTEMPTS || !llm::mentions_context_overflow(&error) || dropped >= starts.len() {
                return Err(CompactionError::Request(error));
            }
        }

        Err(CompactionError::TooLong)
    }

    /// One lean request. A refusal another account may not make asks that account instead, which the rest of the
    /// summary keeps.
    async fn ask_lean(
        &self,
        input: &SummaryInput<'_>,
        messages: Vec<ChatMessage>,
        moved: &mut Option<Resolved>,
        spent: &mut Spent,
    ) -> Result<String, Failure> {
        loop {
            let resolved = moved.as_ref().unwrap_or(&input.action.resolved);
            let shot = OneShot {
                system: String::new(),
                messages: messages.clone(),
                tools: self.tool_specs(resolved.model.profile, Some(&input.action.workspace)),
                max_tokens: SUMMARY_MAX_TOKENS,
                timeout: SUMMARY_TIMEOUT,
                shown_in: Some(input.session_id.into()),
                cache_key: None,
            };
            let failure = match self.complete(resolved, shot).await {
                Ok(answer) => return Ok(spent.take(&resolved.model, answer)),
                Err(failure) => failure,
            };
            spent.add(&resolved.model, failure.usage());

            let next = self
                .leave_refusing_account_for(input.session_id, resolved, &failure)
                .await;
            match next {
                Some(next) => *moved = Some(next),
                None => return Err(failure),
            }
        }
    }

    /// The lean summary request for the head from message `from`, noting when older turns were left out.
    fn lean_messages(&self, input: &SummaryInput<'_>, from: usize, trimmed: bool) -> Vec<ChatMessage> {
        let mut messages = Vec::new();
        if let Some(previous) = input.previous {
            convert::push(&mut messages, llm::Role::User, vec![Block::Text(wrap(previous))]);
        }
        if trimmed {
            let note = "(The oldest part of the conversation was left out to fit.)";
            convert::push(&mut messages, llm::Role::User, vec![Block::Text(note.into())]);
        }

        let catalog = self.catalog.read().unwrap();
        let target = convert::OnCatalog {
            model: &input.action.resolved.model_ref,
            catalog: &catalog,
            account: input.action.resolved.account.as_deref(),
            antigravity: None,
        };
        convert::append(&mut messages, input.head[from..].iter().copied(), &target);

        lean(&mut messages);
        convert::push(
            &mut messages,
            llm::Role::User,
            vec![Block::Text(input.instructions.into())],
        );

        messages
    }
}

/// The previous summary, carrying a split turn's prompt so a second compaction does not lose it.
fn previous_summary(view: &View<'_>) -> Option<String> {
    let summary = view.summary.as_ref()?;
    let previous = match view.request {
        Some(request) => format!(
            "{summary}\n\nUser request preceding the retained steps:\n\n{}",
            text_of(request)
        ),
        None => summary.clone(),
    };

    Some(previous)
}

/// What a compaction's requests used and cost, each priced on the model it ran on.
#[derive(Default)]
struct Spent {
    usage: crate::session::types::Usage,
    cost: f64,
}

impl Spent {
    fn add(&mut self, model: &Model, usage: crate::session::types::Usage) {
        self.cost += super::turn::cost(model, usage);
        self.usage.input += usage.input;
        self.usage.output += usage.output;
        self.usage.cache_read += usage.cache_read;
        self.usage.cache_write += usage.cache_write;
    }

    /// Counts a reply's usage and hands back its text.
    fn take(&mut self, model: &Model, answer: Answer) -> String {
        self.add(model, answer.usage);
        answer.text
    }
}

/// What a summary needs of the history: images and PDFs only by mention, the start of each tool result,
/// each long string a tool was given (a whole file to write) and each very long text.
fn lean(messages: &mut [ChatMessage]) {
    for block in messages.iter_mut().flat_map(|message| message.blocks.iter_mut()) {
        match block {
            Block::Image { mime, .. } | Block::Stored { mime, .. } => {
                *block = Block::Text(format!("[a {mime} file was attached here]"));
            }
            Block::Pdf { .. } => *block = Block::Text("[a PDF was attached here]".into()),
            Block::Media(file) => *block = Block::Text(llm::mention(file)),
            Block::ToolResult { content, .. } => cut(content, SUMMARY_TOOL_CHARS),
            Block::ToolUse { input, .. } => cut_strings(input),
            Block::Text(text) => cut(text, SUMMARY_TEXT_CHARS),
            _ => {}
        }
    }
}

fn cut(text: &mut String, keep: usize) {
    if let Some((end, _)) = text.char_indices().nth(keep) {
        text.truncate(end);
        text.push_str("\n[... cut for the summary]");
    }
}

fn cut_strings(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => cut(text, SUMMARY_TOOL_CHARS),
        serde_json::Value::Array(items) => items.iter_mut().for_each(cut_strings),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(cut_strings),
        _ => {}
    }
}

/// Whether the last reply is recent enough for the provider to still hold its prompt cache.
/// Five minutes is Anthropic's default and the shortest common cache lifetime.
fn warm(window: &[MessageWithParts]) -> bool {
    let last = window
        .iter()
        .rev()
        .find(|message| message.info.role == Role::Assistant && !message.info.summary);

    last.and_then(|message| message.info.finished_at)
        .is_some_and(|at| id::now_ms() - at < CACHE_WARM_MS)
}

/// How much recent history stays verbatim, in estimated tokens, for the model that will read it.
fn tail_budget(model: &Model) -> usize {
    usize::try_from((model.compaction_point() / 4).clamp(TAIL_MIN_TOKENS, TAIL_MAX_TOKENS)).unwrap_or(usize::MAX)
}

/// The summary as the model's opening context.
fn wrap(summary: &str) -> String {
    format!(
        "This conversation was compacted to fit the context window. Summary of the earlier part:\n\n{summary}\n\n\
         The most recent messages follow. Reconcile the original goal and later corrections with the summary and recent results. \
         Continue at the first unfinished step. Check actual state before repeating work or reporting success."
    )
}

fn is_marker(message: &MessageWithParts) -> bool {
    message.info.summary || boundary(message).is_some()
}

/// `Some(tail_from)` for a compaction boundary.
fn boundary(message: &MessageWithParts) -> Option<Option<String>> {
    message.parts.iter().find_map(|row| match &row.part {
        Part::Compaction { tail_from, .. } => Some(tail_from.clone()),
        _ => None,
    })
}

fn text_of(message: &MessageWithParts) -> String {
    message
        .parts
        .iter()
        .filter_map(|row| match &row.part {
            Part::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn turn_starts(messages: &[&MessageWithParts]) -> Vec<usize> {
    messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.info.role == Role::User)
        .map(|(index, _)| index)
        .collect()
}

/// Where the verbatim tail begins: whole turns from the end within both limits, leaving something to summarise.
/// When even the last turn does not fit, its newest steps are kept from a reply onward.
/// `None` summarises everything.
fn tail_start(messages: &[&MessageWithParts], budget: usize) -> Option<usize> {
    let starts = turn_starts(messages);
    let mut chosen = None;
    for &start in starts.iter().rev().take(TAIL_TURNS) {
        if start == 0 || estimate(&messages[start..]) > budget {
            break;
        }
        chosen = Some(start);
    }

    chosen.or_else(|| split_turn(messages, starts.last().copied().unwrap_or(0), budget))
}

/// The earliest reply of the turn starting at `turn` from which the rest fits the tail budget.
fn split_turn(messages: &[&MessageWithParts], turn: usize, budget: usize) -> Option<usize> {
    let mut size = 0;
    let mut chosen = None;
    for index in (turn + 1..messages.len()).rev() {
        size = estimate(&messages[index..=index]).saturating_add(size);
        if size > budget {
            break;
        }
        if messages[index].info.role == Role::Assistant {
            chosen = Some(index);
        }
    }

    chosen
}

/// Roughly four characters a token; close enough to budget a tail.
fn estimate(messages: &[&MessageWithParts]) -> usize {
    let parts = || {
        messages
            .iter()
            .flat_map(|message| &message.parts)
            .filter(|row| !matches!(&row.part, Part::ToolCall { metadata: Some(meta), .. } if meta.cell.is_some()))
    };
    let chars: usize = parts()
        .map(|row| match &row.part {
            Part::Text { text }
            | Part::Nudge { text }
            | Part::Context { text, .. }
            | Part::Reasoning { text, .. }
            | Part::TaskResult { text, .. } => text.len(),
            Part::ToolCall { input, output, .. } => input.to_string().len() + output.as_ref().map_or(0, String::len),
            Part::File { url, .. } => url.len(),
            Part::Clarification { request_id, items } => super::convert::clarification_text(request_id, items).len(),
            Part::ProcessExit { .. } => super::processes::exit_text(&row.part).len(),
            Part::InstructionUpdate { changes, .. } => super::convert::instruction_text(changes).len(),
            Part::Continuation { text } => text.len(),
            Part::Compaction { .. } | Part::EffortUpdate { .. } | Part::Command { .. } | Part::Unknown { .. } => 0,
        })
        .sum();
    let returned = parts()
        .map(|row| returned_tokens(&row.part))
        .fold(0, usize::saturating_add);

    (chars / 4).saturating_add(returned)
}

/// Audio and video of a prompt count by how long they play. Files a call returned go out beside its result. A PDF's cost is unknown here and can be huge, so it never fits.
fn returned_tokens(part: &Part) -> usize {
    if let Part::File {
        mime,
        media: Some(media),
        ..
    } = part
    {
        return drift_types::media::tokens(mime, media);
    }
    let Part::ToolCall { metadata, .. } = part else {
        return 0;
    };
    if convert::is_cleared(metadata.as_deref()) {
        return 0;
    }

    crate::tool::image::stored(metadata.as_deref())
        .iter()
        .map(|file| {
            if file.mime.starts_with("image/") {
                RETURNED_IMAGE_TOKENS
            } else {
                usize::MAX
            }
        })
        .fold(0, usize::saturating_add)
}

#[cfg(test)]
mod tests;

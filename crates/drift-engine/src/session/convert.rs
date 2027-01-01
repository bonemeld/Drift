//! Stored transcript to model messages. Tool results become the user turn that follows each call.

use crate::llm::catalog::Catalog;
use crate::llm::{Block, ChatMessage, Role as LlmRole};
use crate::session::types::{MessageStatus, MessageWithParts, ModelRef, Part, Role, ToolStatus};

/// The model a request's history is for: reasoning signatures validate only with the model and account that made them.
pub(crate) trait Target {
    fn wrote(&self, model: &ModelRef, account: Option<&str>) -> bool;

    /// The model is Antigravity's: its prompts carry the time they were sent and a note when the model changed, and
    /// the engine's news reads as Antigravity's system messages.
    fn antigravity(&self) -> bool {
        false
    }

    /// For an Antigravity model, the history before the first message sent.
    fn past(&self) -> Option<&Past> {
        None
    }

    /// A model as Antigravity names it in a note, with its level.
    fn named(&self, _model: &ModelRef, _variant: Option<&str>) -> String {
        String::new()
    }
}

/// This entry or any that runs the same model, a mode and its base (`Catalog::same_model`), sent by the same account.
pub(crate) struct OnCatalog<'a> {
    pub model: &'a ModelRef,
    pub catalog: &'a Catalog,
    pub account: Option<&'a str>,
    /// For an Antigravity model: what its request says of the history it does not carry.
    pub antigravity: Option<&'a Past>,
}

/// What an Antigravity request says of the history before its first message.
#[derive(Clone, Debug, Default)]
pub(crate) struct Past {
    /// The prompts the latest compaction summarised, in order.
    pub typed: Vec<String>,
    /// The model and level of the prompt before the first one sent; `None` when the conversation starts there.
    pub previous: Option<(ModelRef, Option<String>)>,
}

/// Exactly this entry.
impl Target for ModelRef {
    fn wrote(&self, model: &ModelRef, _account: Option<&str>) -> bool {
        self == model
    }
}

impl Target for OnCatalog<'_> {
    fn wrote(&self, model: &ModelRef, account: Option<&str>) -> bool {
        // A reply from before accounts were recorded came from the provider's only account, stored under its name.
        let signer = |model: &ModelRef, account: Option<&str>| account.unwrap_or(&model.provider).to_string();

        self.catalog.same_model(self.model, model) && signer(model, account) == signer(self.model, self.account)
    }

    fn past(&self) -> Option<&Past> {
        self.antigravity
    }

    fn named(&self, model: &ModelRef, variant: Option<&str>) -> String {
        let name = self
            .catalog
            .providers
            .get(&model.provider)
            .and_then(|provider| provider.models.get(&model.model))
            .map_or_else(|| model.model.clone(), |found| found.name.clone());
        match variant {
            Some(level) => format!("{name} ({})", level_name(level)),
            None => name,
        }
    }

    fn antigravity(&self) -> bool {
        self.model.provider == "google" && self.model.model.starts_with(crate::llm::antigravity::PREFIX)
    }
}

/// Only what the provider actually finished is replayed; failed and still-streaming attempts are audit history.
fn replayable(message: &MessageWithParts) -> bool {
    message.info.role == Role::User || matches!(message.info.status, MessageStatus::Done | MessageStatus::Aborted)
}

/// Converts `transcript` onto `out`, merging with what is already there, for `target`.
pub(crate) fn append<'a>(
    out: &mut Vec<ChatMessage>,
    transcript: impl IntoIterator<Item = &'a MessageWithParts>,
    target: &impl Target,
) {
    let mut used = std::collections::HashSet::new();
    // The model and level the last prompt ran at, for Antigravity's note when they change.
    let mut previous = target.past().map(|past| past.previous.clone());

    for message in transcript.into_iter().filter(|message| replayable(message)) {
        match message.info.role {
            Role::User => {
                let mut blocks = if target.antigravity() {
                    antigravity_blocks(message)
                } else {
                    user_blocks(message)
                };
                let typed = message.parts.iter().any(|row| matches!(row.part, Part::Text { .. }));
                if typed && target.antigravity() {
                    blocks.push(Block::Text(crate::llm::antigravity::sent_at(message.info.created_at)));
                    blocks.extend(model_note(target, &mut previous, message));
                }
                push(out, LlmRole::User, blocks);
            }
            Role::Assistant => {
                let account = message.info.account.as_deref();
                let same_model = message
                    .info
                    .model
                    .as_ref()
                    .is_some_and(|model| target.wrote(model, account));
                let mut calls = assistant_blocks(message, same_model);
                if !target.antigravity() {
                    calls.iter_mut().for_each(as_drift);
                }
                let mut results = result_blocks(message);
                unique_ids(&mut used, &mut calls, &mut results);
                // An update saved between steps follows the results it came after.
                results.extend(message.parts.iter().filter_map(|row| match &row.part {
                    Part::InstructionUpdate { changes, .. } => Some(Block::Reminder(instruction_text(changes))),
                    Part::EffortUpdate { effort, .. } => Some(Block::Effort(effort.clone())),
                    Part::Continuation { text } => Some(Block::Reminder(format!(
                        "<system-reminder>\n{text}\n</system-reminder>"
                    ))),
                    _ => None,
                }));
                push(out, LlmRole::Assistant, calls);
                push(out, LlmRole::User, results);
            }
        }
    }
}

/// Older sessions may repeat ids that providers reject, such as Gemini's call_1 in every step.
/// Repeated ids are suffixed on the call and its corresponding result, the nth result going to the nth call.
fn unique_ids(used: &mut std::collections::HashSet<String>, calls: &mut [Block], results: &mut [Block]) {
    let mut sent = Vec::new();
    for block in calls.iter_mut() {
        let Block::ToolUse { id, .. } = unsigned_mut(block) else {
            continue;
        };
        if !used.insert(id.clone()) {
            let fresh = (2..)
                .map(|index| format!("{id}_{index}"))
                .find(|candidate| !used.contains(candidate))
                .unwrap_or_default();
            used.insert(fresh.clone());
            sent.push((std::mem::replace(id, fresh.clone()), fresh));
        } else {
            sent.push((id.clone(), id.clone()));
        }
    }

    for block in results.iter_mut() {
        let Block::ToolResult { call_id, .. } = block else {
            continue;
        };
        if let Some(index) = sent.iter().position(|(old, _)| old == call_id) {
            *call_id = sent.remove(index).1;
        }
    }
}

/// Unwraps provider signatures while leaving the stored block and its signature intact.
fn unsigned_mut(block: &mut Block) -> &mut Block {
    match block {
        Block::Signed { part, .. } => unsigned_mut(part),
        other => other,
    }
}

/// Adjacent messages of one role merge, since providers reject two in a row.
pub(crate) fn push(out: &mut Vec<ChatMessage>, role: LlmRole, blocks: Vec<Block>) {
    if blocks.is_empty() {
        return;
    }

    match out.last_mut() {
        Some(last) if last.role == role => last.blocks.extend(blocks),
        _ => out.push(ChatMessage { role, blocks }),
    }
}

/// Antigravity's note on a prompt whose model or level differs from the last prompt's, or that starts the conversation.
fn model_note(
    target: &impl Target,
    previous: &mut Option<Option<(ModelRef, Option<String>)>>,
    message: &MessageWithParts,
) -> Option<Block> {
    let model = message.info.model.clone()?;
    let now = Some((model, message.info.variant.clone()));
    let before = previous.replace(now.clone())?;
    if before == now {
        return None;
    }
    let name = |pick: &Option<(ModelRef, Option<String>)>| match pick {
        Some((model, variant)) => target.named(model, variant.as_deref()),
        None => "None".to_string(),
    };

    Some(Block::Text(crate::llm::antigravity::model_note(
        &name(&before),
        &name(&now),
    )))
}

/// A level as Antigravity's picker names it: `High`, `XHigh`.
fn level_name(level: &str) -> String {
    match level.strip_prefix('x') {
        Some(rest) => format!("X{}", level_name(rest)),
        None => level
            .chars()
            .take(1)
            .flat_map(char::to_uppercase)
            .chain(level.chars().skip(1))
            .collect(),
    }
}

/// As [`user_blocks`], with the engine's news (a background command's end, a worker's reply) as Antigravity tells it.
fn antigravity_blocks(message: &MessageWithParts) -> Vec<Block> {
    let at = message.info.created_at;
    let news = |row: &super::types::PartRow| crate::llm::antigravity::notice(&row.part, at).map(Block::Text);
    if !message.parts.iter().any(|row| news(row).is_some()) {
        return user_blocks(message);
    }

    message
        .parts
        .iter()
        .filter_map(|row| news(row).or_else(|| user_block(&row.part)))
        .collect()
}

/// Maps user text, engine context and supported attachment parts into model blocks.
fn user_blocks(message: &MessageWithParts) -> Vec<Block> {
    message
        .parts
        .iter()
        .flat_map(|row| match &row.part {
            // A pasted image is followed by the number `save_image` knows it by.
            Part::File {
                mime,
                url,
                image: Some(number),
                ..
            } if mime.starts_with("image/") => url
                .split_once(',')
                .map(|(_, data)| {
                    vec![
                        Block::Image {
                            mime: mime.clone(),
                            base64: data.to_string(),
                        },
                        Block::Text(format!("[Image {number}]")),
                    ]
                })
                .unwrap_or_default(),
            _ => user_block(&row.part).into_iter().collect(),
        })
        .collect()
}

fn user_block(part: &Part) -> Option<Block> {
    match part {
        Part::Text { text } | Part::Nudge { text } if !text.is_empty() => Some(Block::Text(text.clone())),
        Part::Context { plugin, text } => {
            let context = format!("<system-reminder>\nFrom the {plugin} plugin:\n{text}\n</system-reminder>");
            Some(Block::Reminder(context))
        }
        Part::File {
            mime,
            name,
            url,
            media: Some(media),
            ..
        } => Some(Block::Media(Box::new(crate::llm::Attached {
            mime: mime.clone(),
            name: name.clone(),
            path: super::attach::media_path(url)?.to_string_lossy().into_owned(),
            media: media.clone(),
            refused: false,
            base64: String::new(),
        }))),
        Part::File { mime, url, .. } if mime.starts_with("image/") => {
            url.split_once(',').map(|(_, data)| Block::Image {
                mime: mime.clone(),
                base64: data.to_string(),
            })
        }
        Part::File { mime, url, .. } if mime.starts_with("text/") => super::attach::data_text(url).map(Block::Text),
        Part::File { mime, url, .. } if mime.eq_ignore_ascii_case(crate::tool::image::PDF) => {
            url.split_once(',').map(|(_, data)| Block::Pdf {
                base64: data.to_string(),
            })
        }
        Part::TaskResult {
            task_id,
            description,
            outcome,
            text,
            ..
        } if outcome == super::tasks::MESSAGE => {
            Some(Block::Text(super::tasks::message_text(task_id, description, text)))
        }
        Part::TaskResult {
            task_id,
            description,
            outcome,
            text,
            ..
        } => Some(Block::Text(format!(
            "<task-result id=\"{task_id}\" description=\"{description}\" outcome=\"{outcome}\">\n{text}\n</task-result>"
        ))),
        Part::Clarification { request_id, items } => Some(Block::Text(clarification_text(request_id, items))),
        Part::ProcessExit { .. } => Some(Block::Text(super::processes::exit_text(part))),
        Part::InstructionUpdate { changes, .. } => Some(Block::Reminder(instruction_text(changes))),
        Part::EffortUpdate { effort, .. } => Some(Block::Effort(effort.clone())),
        Part::Continuation { text } => Some(Block::Reminder(format!(
            "<system-reminder>\n{text}\n</system-reminder>"
        ))),
        _ => None,
    }
}

/// What the model reads for changed instruction sources: each one's new text, or that it no longer applies.
pub(super) fn instruction_text(changes: &[super::types::InstructionChange]) -> String {
    let mut text = String::from(
        "<system-reminder>\nThese instructions changed since this conversation began; they replace what the system prompt says about them.",
    );
    for change in changes {
        match &change.text {
            Some(now) => {
                text.push_str("\n\n");
                text.push_str(now.trim_end());
            }
            None => {
                text.push_str("\n\n");
                text.push_str(&change.title);
                text.push_str(" no longer applies.");
            }
        }
    }
    text.push_str("\n</system-reminder>");

    text
}

/// How the model reads an answer that arrives after it moved on.
pub(crate) fn clarification_text(request_id: &str, items: &[super::types::Clarified]) -> String {
    let answers: Vec<_> = items
        .iter()
        .map(|item| format!("{}\nAnswer: {}", item.question, item.answers.join(", ")))
        .collect();

    format!(
        "<question-answer id=\"{request_id}\">\n\
         The user answered the question you asked earlier.\n\n{}\n</question-answer>",
        answers.join("\n\n")
    )
}

/// For routes without preserved thinking, limit unsigned reasoning to the turn that wrote it.
/// A steered prompt and a prompt after Stop can both follow tool results, so `started` identifies the turn.
/// Provider-signed reasoning is retained for the adapter to validate.
pub(super) fn drop_earlier_reasoning(transcript: &mut [MessageWithParts], started: Option<&str>) {
    let Some(started) = started else { return };

    for message in transcript
        .iter_mut()
        .filter(|message| message.info.role == Role::Assistant && message.info.id.as_str() < started)
    {
        message.parts.retain(|row| {
            row.provider_signature.is_some()
                || !matches!(
                    row.part,
                    Part::Reasoning {
                        signature: None,
                        redacted: None,
                        ..
                    }
                )
        });
    }
}

/// Reasoning is replayed only to the model and account that wrote it, never as ordinary assistant text.
/// Unsigned reasoning requires a finished reply.
/// Each provider adapter decides which reasoning fields its wire accepts.
fn assistant_blocks(message: &MessageWithParts, same_model: bool) -> Vec<Block> {
    let finished = message.info.status == MessageStatus::Done;

    message
        .parts
        .iter()
        .filter_map(|row| {
            let signed = row.provider_signature.is_some();
            let block = match &row.part {
                Part::Text { text } if !text.is_empty() || (same_model && signed) => Some(Block::Text(text.clone())),
                Part::Reasoning {
                    text,
                    signature,
                    redacted,
                } if same_model
                    && (signed || signature.is_some() || redacted.is_some() || (finished && !text.is_empty())) =>
                {
                    Some(Block::Reasoning {
                        text: text.clone(),
                        signature: signature.clone(),
                        redacted: redacted.clone(),
                    })
                }
                Part::ToolCall {
                    metadata: Some(metadata),
                    ..
                } if metadata.engine_command.is_some() || metadata.cell.is_some() => None,
                Part::ToolCall {
                    call_id,
                    name,
                    input,
                    status,
                    output,
                    ..
                } => replayed_input(input, *status, output.as_deref()).map(|input| Block::ToolUse {
                    id: call_id.clone(),
                    name: name.clone(),
                    input,
                }),
                _ => None,
            }?;

            Some(match row.provider_signature.as_ref().filter(|_| same_model) {
                Some(signature) => Block::Signed {
                    part: Box::new(block),
                    signature: signature.clone(),
                },
                None => block,
            })
        })
        .collect()
}

/// A call Antigravity's model made, as this other model would have made it.
fn as_drift(block: &mut Block) {
    if let Block::ToolUse { input, .. } = unsigned_mut(block) {
        crate::llm::antigravity::as_drift(input);
    }
}

/// A call with malformed arguments is replayed as {} after its parse error has been saved as a result.
/// A call cut off before a result was saved is omitted.
fn replayed_input(input: &serde_json::Value, status: ToolStatus, output: Option<&str>) -> Option<serde_json::Value> {
    match input {
        serde_json::Value::Object(_) => Some(input.clone()),
        _ if status == ToolStatus::Error && output.is_some() => Some(serde_json::json!({})),
        _ => None,
    }
}

/// What a cleared tool result sends instead of its output.
pub(super) const CLEARED_RESULT: &str = "[Old tool result content cleared; if you need it again, fetch only the part you need, such as a grep or a ranged read]";

pub(super) fn is_cleared(metadata: Option<&crate::session::types::ToolMetadata>) -> bool {
    metadata.is_some_and(|metadata| metadata.cleared == Some(true))
}

fn command_result(command: &str, name: &str, input: &serde_json::Value, content: &str, is_error: bool) -> Block {
    if name == "skill" && !is_error && content != CLEARED_RESULT {
        let skill = input["name"].as_str().unwrap_or(command);
        return Block::Text(format!(
            "The /{command} command already loaded the {skill} skill. Follow these instructions without reloading it:\n{content}"
        ));
    }
    let ran = input["command"]
        .as_str()
        .filter(|_| name == "bash")
        .map(|line| format!(" ran `{line}`, which"))
        .unwrap_or_default();
    let ending = if is_error { "failed" } else { "returned" };
    Block::Text(format!("The /{command} command{ran} {ending}:\n{content}"))
}

/// Every replayed call needs a result or the provider rejects the transcript; unfinished ones say so.
/// Calls with malformed arguments that were not replayed get no result either.
/// Returned images follow all results, because providers require results first in the user turn.
fn result_blocks(message: &MessageWithParts) -> Vec<Block> {
    let mut results = Vec::new();
    let mut images = Vec::new();

    for row in &message.parts {
        let Part::ToolCall {
            call_id,
            name,
            status,
            output,
            input,
            metadata,
            ..
        } = &row.part
        else {
            continue;
        };
        // A call a script made reaches the model through the script's own result.
        let scripted = metadata.as_ref().is_some_and(|metadata| metadata.cell.is_some());
        if scripted || replayed_input(input, *status, output.as_deref()).is_none() {
            continue;
        }

        let (content, is_error) = match (status, output) {
            _ if is_cleared(metadata.as_deref()) => (CLEARED_RESULT.into(), false),
            (ToolStatus::Done, Some(output)) => (output.clone(), false),
            (ToolStatus::Error | ToolStatus::Denied, Some(output)) => (output.clone(), true),
            (ToolStatus::Denied, None) => ("The user denied permission for this call.".into(), true),
            _ => ("This call was interrupted before it produced a result.".into(), true),
        };

        if let Some(command) = metadata
            .as_ref()
            .and_then(|metadata| metadata.engine_command.as_deref())
        {
            results.push(command_result(command, name, input, &content, is_error));
        } else {
            results.push(Block::ToolResult {
                call_id: call_id.clone(),
                content,
                is_error,
            });
        }

        let returned = crate::tool::image::stored(metadata.as_deref());
        if !returned.is_empty() && !is_cleared(metadata.as_deref()) {
            images.push(Block::Text(format!("The {name} call ({call_id}) returned this:")));
            images.extend(returned.into_iter().map(|image| Block::Stored {
                mime: image.mime,
                hash: image.hash,
            }));
        }
    }

    results.extend(images);
    results
}

#[cfg(test)]
mod tests;

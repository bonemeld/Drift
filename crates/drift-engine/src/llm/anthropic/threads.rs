//! Message threads, as Claude Code 2.1.354 sends them on a subscription: the server keeps a conversation's system
//! prompt, tools and history, so a request that continues its last reply sends only the messages after it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::llm::{Chunk, Error};

pub(super) const BETA: &str = "message-threads-2026-08-12";
/// What the server keeps with a thread, so a request continuing it leaves them out.
const KEPT: [&str; 2] = ["system", "tools"];
/// What changes with every request; everything else must match for a thread to go on.
const PER_REQUEST: [&str; 3] = ["messages", "stream", "thread"];
/// Conversations remembered at once; the one used longest ago goes first.
const MOST: usize = 512;

type Hash = [u8; 32];

/// Each conversation's last reply the server can continue from.
#[derive(Default)]
pub(super) struct Threads {
    last: Mutex<HashMap<String, Last>>,
}

/// A completed reply: its id, the settings and history it answered, and what it said.
struct Last {
    id: String,
    settings: Hash,
    history: Vec<Hash>,
    reply: Hash,
    used: u64,
}

impl Threads {
    pub(super) fn shared() -> Arc<Self> {
        static THREADS: OnceLock<Arc<Threads>> = OnceLock::new();
        THREADS.get_or_init(Arc::default).clone()
    }

    /// The body continuing `key`'s thread when the server has everything before its new messages. The reply is
    /// taken either way: the server lets each reply be continued once.
    pub(super) fn continuing(&self, key: &str, body: &Value) -> Option<Value> {
        let last = self.last.lock().unwrap().remove(key)?;
        let messages = body["messages"].as_array()?;
        let (said, new) = messages.get(last.history.len()..)?.split_first()?;
        let follows = last.settings == settings(body)
            && !new.is_empty()
            && said["role"] == "assistant"
            && reply_hash(said["content"].as_array()?) == last.reply
            && messages
                .iter()
                .map(hash)
                .take(last.history.len())
                .eq(last.history.iter().copied());
        if !follows {
            return None;
        }

        let mut fields = fields_without(body, &KEPT);
        fields.insert("system".into(), Value::Array(billing(body)));
        fields.insert("messages".into(), Value::Array(new.to_vec()));
        fields.insert(
            "thread".into(),
            json!({ "type": "continue", "previous_message_id": last.id }),
        );

        Some(Value::Object(fields))
    }

    fn keep(&self, key: String, mut last: Last) {
        let mut known = self.last.lock().unwrap();
        last.used = known.values().map(|last| last.used + 1).max().unwrap_or(0);
        known.insert(key, last);
        if known.len() > MOST
            && let Some(oldest) = known
                .iter()
                .min_by_key(|(_, last)| last.used)
                .map(|(key, _)| key.clone())
        {
            known.remove(&oldest);
        }
    }
}

/// Starts a new thread holding the whole of `body`.
pub(super) fn create(body: &mut Value) {
    body["thread"] = json!({ "type": "create" });
}

/// The server no longer has the thread, or it moved on or changed: the conversation is sent whole instead.
pub(super) fn lost(error: &Error) -> bool {
    matches!(error, Error::Api { kind, .. } if kind.starts_with("thread_"))
}

/// Keeps a reply as it streams and, once it completes, as the reply its conversation's next request continues.
#[derive(Clone)]
pub(super) struct Recorder {
    threads: Arc<Threads>,
    key: String,
    settings: Hash,
    history: Vec<Hash>,
    id: Option<String>,
    said: Vec<Value>,
}

impl Recorder {
    /// For a reply to the whole of `body`, before a continuing request leaves any of it out.
    pub(super) fn new(threads: Arc<Threads>, key: &str, body: &Value) -> Self {
        Self {
            threads,
            key: key.to_string(),
            settings: settings(body),
            history: body["messages"].as_array().into_iter().flatten().map(hash).collect(),
            id: None,
            said: Vec::new(),
        }
    }

    pub(super) fn event(&mut self, event: &str, data: &str) {
        match event {
            "message_start" => {
                let value: Value = serde_json::from_str(data).unwrap_or_default();
                self.id = value["message"]["id"].as_str().map(str::to_string);
            }
            "message_stop" => {
                if let Some(id) = self.id.take() {
                    let last = Last {
                        id,
                        settings: self.settings,
                        history: std::mem::take(&mut self.history),
                        reply: reply_hash(&self.said),
                        used: 0,
                    };
                    self.threads.keep(self.key.clone(), last);
                }
            }
            _ => {}
        }
    }

    /// Sees a chunk before tool names lose their subscription prefix, as the history will send them.
    pub(super) fn chunk(&mut self, chunk: &Chunk) {
        match chunk {
            Chunk::TextStart => self.said.push(json!({ "type": "text", "text": "" })),
            Chunk::TextDelta(text) => {
                if let Some(Value::String(said)) = self.said.last_mut().map(|block| &mut block["text"]) {
                    said.push_str(text);
                }
            }
            Chunk::ToolUseStart { id, name } => self.said.push(json!({ "type": "tool_use", "id": id, "name": name })),
            _ => {}
        }
    }
}

/// What a reply said as both sides agree on it: its text and its calls, without thinking or call input.
fn reply_hash(blocks: &[Value]) -> Hash {
    let said: Vec<Value> = blocks
        .iter()
        .filter_map(|block| match block["type"].as_str() {
            Some("text") if block["text"].as_str().is_some_and(|text| !text.is_empty()) => Some(json!(block["text"])),
            Some("tool_use") => Some(json!([block["id"], block["name"]])),
            _ => None,
        })
        .collect();

    Sha256::digest(Value::Array(said).to_string()).into()
}

/// The billing block, the one part of the system prompt Claude Code still sends when continuing.
fn billing(body: &Value) -> Vec<Value> {
    let billed = |block: &&Value| {
        block["text"]
            .as_str()
            .is_some_and(|text| text.starts_with("x-anthropic-billing-header:"))
    };

    body["system"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(billed)
        .cloned()
        .collect()
}

fn settings(body: &Value) -> Hash {
    Sha256::digest(Value::Object(fields_without(body, &PER_REQUEST)).to_string()).into()
}

fn fields_without(body: &Value, omitted: &[&str]) -> Map<String, Value> {
    body.as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| !omitted.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// A message as sent, without the cache breakpoints that move to the newest messages each request.
fn hash(message: &Value) -> Hash {
    let mut message = message.clone();
    unmark(&mut message);

    Sha256::digest(message.to_string()).into()
}

fn unmark(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.remove("cache_control");
            fields.values_mut().for_each(unmark);
        }
        Value::Array(items) => items.iter_mut().for_each(unmark),
        _ => {}
    }
}

#[cfg(test)]
mod tests;

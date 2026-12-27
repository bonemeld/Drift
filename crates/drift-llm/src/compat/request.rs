use crate::{Block, ChatMessage, Request, Role};
use serde_json::{Value, json};

#[cfg(test)]
pub(super) fn body(request: &Request) -> Value {
    wire_body(request, false)
}

pub(super) fn wire_body(request: &Request, gateway: bool) -> Value {
    let mut messages = Vec::new();
    if !request.system.is_empty() {
        messages.push(json!({ "role": "system", "content": request.system }));
    }

    let encode = if gateway { gateway_message } else { message };
    messages.extend(request.messages.iter().flat_map(encode));
    let mut body = json!({
        "model": request.model, "messages": messages, "stream": true,
        "stream_options": { "include_usage": true }, "max_tokens": request.max_tokens,
    });

    if !request.tools.is_empty() {
        body["tools"] = request.tools.iter().map(tool_definition).collect();
        if request.no_tool_calls {
            body["tool_choice"] = json!("none");
        }
    }
    if let Some(temperature) = request.temperature {
        body["temperature"] = json!(temperature);
    }
    if let Some(top_p) = request.top_p {
        body["top_p"] = json!(top_p);
    }

    body
}

fn tool_definition(tool: &crate::ToolSpec) -> Value {
    let function = json!({
        "name": tool.name, "description": tool.description, "parameters": tool.parameters(),
    });

    json!({ "type": "function", "function": function })
}

/// Models OpenRouter caches only at Anthropic-style breakpoints: Claude (`anthropic/...`, or `~anthropic/...` for its
/// moving aliases) and Qwen, which Alibaba serves with explicit caching.
pub(super) fn takes_breakpoints(model: &str) -> bool {
    let model = model.trim_start_matches('~');
    model.starts_with("anthropic/") || model.starts_with("qwen/")
}

/// Marks the system prompt and the last `turns` user turns with Anthropic's cache breakpoints, kept for an hour when
/// `hour` is set. A turn is the run of tool and user messages between assistant replies.
/// This lets a tool loop keep caching beyond the prompt that started it.
pub(super) fn mark_breakpoints(body: &mut Value, hour: bool, turns: usize) {
    let Some(messages) = body["messages"].as_array_mut() else {
        return;
    };
    let ephemeral = || {
        if hour {
            json!({ "type": "ephemeral", "ttl": "1h" })
        } else {
            json!({ "type": "ephemeral" })
        }
    };

    if let Some(system) = messages.iter_mut().find(|message| message["role"] == "system") {
        let text = system["content"].as_str().unwrap_or_default().to_string();
        system["content"] = json!([{ "type": "text", "text": text, "cache_control": ephemeral() }]);
    }

    let mut marked = 0;
    let mut in_turn = false;
    for message in messages.iter_mut().rev() {
        let turn = message["role"] == "user" || message["role"] == "tool";
        if !turn {
            in_turn = false;
            continue;
        }
        if in_turn || marked == turns {
            continue;
        }

        if mark_last_text(message, ephemeral()) {
            in_turn = true;
            marked += 1;
        }
    }
}

/// Claude behind a gateway still takes only `[a-zA-Z0-9_-]` call ids, as on Anthropic's own wire; history from
/// another model (Kimi's `functions.read:0`) is mapped on both the calls and their results.
pub(super) fn claude_call_ids(body: &mut Value) {
    let anthropic = |id: Option<&mut Value>| {
        if let Some(id) = id
            && let Some(text) = id.as_str()
        {
            *id = json!(crate::anthropic::wire_id(text));
        }
    };

    for message in body["messages"].as_array_mut().into_iter().flatten() {
        anthropic(message.get_mut("tool_call_id"));
        let calls = message.get_mut("tool_calls").and_then(Value::as_array_mut);
        calls
            .into_iter()
            .flatten()
            .for_each(|call| anthropic(call.get_mut("id")));
    }
}

/// Marks a message's last non-empty text part; plain tool content becomes a part to carry the breakpoint.
fn mark_last_text(message: &mut Value, control: Value) -> bool {
    if let Some(text) = message["content"]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_string)
    {
        message["content"] = json!([{ "type": "text", "text": text, "cache_control": control }]);
        return true;
    }

    let last = message["content"].as_array_mut().and_then(|parts| {
        parts
            .iter_mut()
            .rev()
            .find(|part| part["type"] == "text" && part["text"] != "")
    });
    match last {
        Some(part) => {
            part["cache_control"] = control;
            true
        }
        None => false,
    }
}

/// Audio's type as `input_audio` names it.
fn audio_format(mime: &str) -> &str {
    match mime {
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        _ => mime.trim_start_matches("audio/"),
    }
}

/// DashScope takes audio as a data URL with no type, not as bare base64.
pub(super) fn dashscope_audio(body: &mut Value) {
    let messages = body["messages"].as_array_mut().into_iter().flatten();
    let parts = messages
        .filter_map(|message| message["content"].as_array_mut())
        .flatten();
    for part in parts.filter(|part| part["type"] == "input_audio") {
        let data = part["input_audio"]["data"].as_str().unwrap_or_default();
        part["input_audio"]["data"] = json!(format!("data:;base64,{data}"));
    }
}

/// The gateway's structured sequence replaces the plain-text rendering of the same reasoning.
fn gateway_message(chat: &ChatMessage) -> Vec<Value> {
    let mut messages = message(chat);
    let details = chat.blocks.iter().filter_map(|block| match block {
        Block::Signed { signature, .. } => signature.strip_prefix(super::ROUTER_DETAILS),
        _ => None,
    });
    let items: Vec<Value> = details
        .filter_map(|raw| serde_json::from_str::<Vec<Value>>(raw).ok())
        .flatten()
        .collect();
    if !items.is_empty()
        && let Some(reply) = messages
            .last_mut()
            .filter(|m| m["role"] == "assistant")
            .and_then(Value::as_object_mut)
    {
        reply.remove("reasoning_content");
        reply.insert("reasoning_details".into(), Value::Array(items));
    }
    messages
}

/// Tool results are their own `tool` messages; everything else folds into one message per role.
pub(super) fn message(message: &ChatMessage) -> Vec<Value> {
    let mut messages = Vec::new();
    let mut content: Vec<Value> = Vec::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    let mut reasoning: Option<String> = None;

    for block in &message.blocks {
        match block.unsigned() {
            Block::Signed { .. } => unreachable!("unsigned blocks cannot be signed"),
            Block::Text(text) | Block::Reminder(text) => content.push(json!({ "type": "text", "text": text })),
            Block::Image { mime, base64 } => {
                let url = format!("data:{mime};base64,{base64}");
                content.push(json!({ "type": "image_url", "image_url": { "url": url } }));
            }
            Block::Reasoning { text, .. } => reasoning.get_or_insert_default().push_str(text),
            Block::ToolUse { id, name, input } => {
                let function = json!({ "name": name, "arguments": input.to_string() });
                tool_calls.push(json!({ "id": id, "type": "function", "function": function }));
            }
            Block::ToolResult { call_id, content, .. } => {
                messages.push(json!({ "role": "tool", "tool_call_id": call_id, "content": content }));
            }
            Block::Pdf { base64 } => {
                let file_data = format!("data:application/pdf;base64,{base64}");
                content.push(json!({ "type": "file", "file": { "filename": "document.pdf", "file_data": file_data } }));
            }
            Block::Media(file) if file.is_video() => {
                let url = format!("data:{};base64,{}", file.mime, file.base64);
                content.push(json!({ "type": "video_url", "video_url": { "url": url } }));
            }
            Block::Media(file) => {
                let audio = json!({ "data": file.base64, "format": audio_format(&file.mime) });
                content.push(json!({ "type": "input_audio", "input_audio": audio }));
            }
            Block::Stored { .. } | Block::Effort(_) => {}
        }
    }

    if content.is_empty() && tool_calls.is_empty() {
        return messages;
    }

    let role = match message.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    let mut item = json!({ "role": role });
    item["content"] = if message.role == Role::Assistant {
        let text = content
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("");
        Value::String(text)
    } else {
        Value::Array(content)
    };
    if !tool_calls.is_empty() {
        item["tool_calls"] = Value::Array(tool_calls);
    }
    if let Some(reasoning) = reasoning.filter(|_| message.role == Role::Assistant) {
        item["reasoning_content"] = Value::String(reasoning);
    }

    // Tool messages must immediately follow their calls; same-turn prose follows those results.
    messages.push(item);

    messages
}

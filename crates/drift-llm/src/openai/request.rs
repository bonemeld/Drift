use crate::catalog::Reasoning;
use crate::{Block, ChatMessage, Request, Role, TOOL_SEARCH, ToolSpec};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The Codex backend takes Responses Lite only with this, as a header over SSE.
pub(super) const LITE_HEADER: &str = "x-openai-internal-codex-responses-lite";
/// The same over a WebSocket, where each request names its headers in `client_metadata`.
const LITE_METADATA: &str = "ws_request_header_x_openai_internal_codex_responses_lite";

pub(super) fn body(request: &Request, subscription: bool) -> Value {
    let loading = Loading::of(request);
    let lite = request.responses_lite && subscription;
    let mut input = if lite { lite_lead(request, &loading) } else { Vec::new() };
    for (index, message) in request.messages.iter().enumerate() {
        input.extend(items(message, &loading));
        // In effect for the responses after it, until another replaces it.
        for mark in request.effort_marks.iter().filter(|mark| mark.after == index) {
            input.push(json!({ "type": "configuration_update", "reasoning": { "effort": mark.effort } }));
        }
    }
    let mut body = json!({
        "model": request.model,
        "input": input,
        "stream": true,
        "store": false,
        "include": ["reasoning.encrypted_content"],
    });

    if lite {
        lite_fields(&mut body);
    } else {
        body["instructions"] = json!(request.system);
        if !request.tools.is_empty() {
            body["tools"] = tool_definitions(request, &loading).into();
        }
    }
    if !request.tools.is_empty() {
        body["tool_choice"] = json!(if request.no_tool_calls { "none" } else { "auto" });
    }
    if let Some(Reasoning::Effort { level }) = &request.reasoning {
        body["reasoning"] = json!({ "effort": level, "summary": "auto" });
        // Codex's default today; pinned so earlier turns' reasoning stays in context if the default changes.
        if subscription {
            body["reasoning"]["context"] = json!("all_turns");
        }
    }
    if let Some(verbosity) = request.verbosity {
        body["text"] = json!({ "verbosity": verbosity });
    }

    // Codex uses the same key on every request of a conversation to share the prompt cache.
    if let Some(key) = &request.cache_key {
        body["prompt_cache_key"] = json!(key);
    }
    if !subscription {
        body["max_output_tokens"] = json!(request.max_tokens);
        if let Some(temperature) = request.temperature {
            body["temperature"] = json!(temperature);
        }
        // Explicit mode with no breakpoints writes nothing to the cache, which a one-off request would pay for unread.
        if !request.cache_conversation && request.cache_writes_billed {
            body["prompt_cache_options"] = json!({ "mode": "explicit" });
        }
    }

    crate::apply_mode(&mut body, request);

    body
}

/// Responses Lite starts the input with what a full request carries beside it, as Codex sends it: the tools, in
/// the `functions` namespace of one `additional_tools` item, then the instructions as a developer message.
fn lite_lead(request: &Request, loading: &Loading) -> Vec<Value> {
    let mut lead = Vec::new();
    if !request.tools.is_empty() {
        let functions = json!({
            "type": "namespace", "name": "functions", "description": "",
            "tools": tool_definitions(request, loading),
        });
        lead.push(json!({ "type": "additional_tools", "role": "developer", "tools": [functions] }));
    }
    lead.push(json!({
        "type": "message", "role": "developer",
        "content": [{ "type": "input_text", "text": request.system }],
    }));

    lead
}

/// What Codex sends with Responses Lite: one call at a time, which Lite requires, every call's encrypted content to
/// replay, and reasoning summaries delivered before the answer they lead to.
fn lite_fields(body: &mut Value) {
    body["parallel_tool_calls"] = json!(false);
    body["include"] = json!(["reasoning.encrypted_content", "output.encrypted_content"]);
    body["stream_options"] = json!({ "reasoning_summary_delivery": "sequential_cutoff" });
    body["client_metadata"] = json!({ LITE_METADATA: "true" });
}

fn tool_definitions(request: &Request, loading: &Loading) -> Vec<Value> {
    request
        .tools
        .iter()
        .map(|tool| tool_definition(tool, loading.searching))
        .collect()
}

/// `tool_search` goes as the Responses tool of that type, run by Drift, when the request defers tools for it to load;
/// a freeform tool (`ToolSpec::freeform`) as a custom tool with its grammar.
fn tool_definition(tool: &ToolSpec, searching: bool) -> Value {
    if searching && tool.name == TOOL_SEARCH {
        return json!({
            "type": "tool_search", "execution": "client", "description": tool.description,
            "parameters": tool.parameters(),
        });
    }
    if let Some(format) = tool.freeform() {
        return json!({ "type": "custom", "name": tool.name, "description": tool.description, "format": format });
    }

    function(tool)
}

fn function(tool: &ToolSpec) -> Value {
    json!({
        "type": "function", "name": tool.name, "description": tool.description,
        "parameters": tool.parameters(), "strict": false,
    })
}

/// How a request's calls go back: `tool_search` calls as `tool_search_call` items answered by `tool_search_output`
/// items that carry the tools each loaded, which the API adds at the end of the context so the cached prefix stays;
/// a freeform tool's as `custom_tool_call` items with their text.
#[derive(Default)]
pub(super) struct Loading<'a> {
    searching: bool,
    request: Option<&'a Request>,
    /// The ids of the conversation's `tool_search` calls, whose results are tool lists.
    calls: BTreeSet<&'a str>,
    /// The request's freeform tools by name.
    freeform: BTreeSet<&'a str>,
    /// The ids of the conversation's calls of freeform tools.
    custom: BTreeSet<&'a str>,
}

impl<'a> Loading<'a> {
    pub(super) fn of(request: &'a Request) -> Self {
        let freeform: BTreeSet<&str> = request
            .tools
            .iter()
            .filter(|tool| tool.freeform().is_some())
            .map(|tool| tool.name.as_str())
            .collect();
        let searching = !request.deferred_tools.is_empty();
        let mut loading = Self {
            searching,
            request: Some(request),
            ..Self::default()
        };

        for block in request.messages.iter().flat_map(|message| &message.blocks) {
            if let Block::ToolUse { id, name, .. } = block.unsigned() {
                if searching && name == TOOL_SEARCH {
                    loading.calls.insert(id);
                }
                if freeform.contains(name.as_str()) {
                    loading.custom.insert(id);
                }
            }
        }
        loading.freeform = freeform;

        loading
    }

    fn call(&self, id: &str, name: &str, input: &Value) -> Value {
        if self.searching && name == TOOL_SEARCH {
            return json!({
                "type": "tool_search_call", "execution": "client", "call_id": id, "status": "completed",
                "arguments": input,
            });
        }
        if self.freeform.contains(name) {
            let text = input[crate::FREEFORM_INPUT].as_str().unwrap_or_default();
            return json!({ "type": "custom_tool_call", "call_id": id, "name": name, "input": text });
        }

        json!({ "type": "function_call", "call_id": id, "name": name, "arguments": input.to_string() })
    }

    /// A search's result is the deferred tools it loaded, none when it found nothing; any other is the call's output.
    fn output(&self, call_id: &str, output: &str) -> Value {
        if self.custom.contains(call_id) {
            return json!({ "type": "custom_tool_call_output", "call_id": call_id, "output": output });
        }
        let Some(request) = self.request.filter(|_| self.calls.contains(call_id)) else {
            return json!({ "type": "function_call_output", "call_id": call_id, "output": output });
        };

        let names = request.tool_references.get(call_id).into_iter().flatten();
        let tools: Vec<Value> = names
            .filter_map(|name| request.deferred_tools.iter().find(|tool| &tool.name == name))
            .map(|tool| {
                let mut definition = function(tool);
                definition["defer_loading"] = json!(true);
                definition
            })
            .collect();

        json!({
            "type": "tool_search_output", "execution": "client", "call_id": call_id, "status": "completed",
            "tools": tools,
        })
    }
}

pub(super) fn items(message: &ChatMessage, loading: &Loading) -> Vec<Value> {
    let role = match message.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    let mut items = Vec::new();
    let mut content: Vec<Value> = Vec::new();
    let flush = |content: &mut Vec<Value>, items: &mut Vec<Value>| {
        if !content.is_empty() {
            items.push(json!({ "role": role, "content": std::mem::take(content) }));
        }
    };

    for block in &message.blocks {
        // An item's own fields Drift does not model (a call's encrypted content, a message's phase) go back as given.
        let (block, kept) = match block {
            Block::Signed { part, signature } => (part.unsigned(), kept_fields(signature)),
            block => (block, None),
        };
        match block {
            Block::Signed { .. } => unreachable!("unsigned blocks cannot be signed"),
            Block::Text(text) if kept.is_some() && message.role == Role::Assistant => {
                flush(&mut content, &mut items);
                let mut item = json!({ "role": role, "content": [{ "type": "output_text", "text": text }] });
                items.push(with_fields(&mut item, kept));
            }
            Block::Text(text) | Block::Reminder(text) if message.role == Role::User => {
                content.push(json!({ "type": "input_text", "text": text }));
            }
            Block::Text(text) | Block::Reminder(text) => content.push(json!({ "type": "output_text", "text": text })),
            Block::Image { mime, base64 } => {
                let image_url = format!("data:{mime};base64,{base64}");
                content.push(json!({ "type": "input_image", "image_url": image_url }));
            }
            Block::Reasoning {
                text,
                signature: Some(encrypted),
                ..
            } => {
                flush(&mut content, &mut items);
                let summary = json!([{ "type": "summary_text", "text": text }]);
                items.push(json!({ "type": "reasoning", "summary": summary, "encrypted_content": encrypted }));
            }
            Block::Pdf { base64 } => {
                let file_data = format!("data:application/pdf;base64,{base64}");
                content.push(json!({ "type": "input_file", "filename": "document.pdf", "file_data": file_data }));
            }
            Block::Media(file) if file.is_video() => {
                let video_url = format!("data:{};base64,{}", file.mime, file.base64);
                content.push(json!({ "type": "input_video", "video_url": video_url }));
            }
            Block::Media(file) => {
                let audio_url = format!("data:{};base64,{}", file.mime, file.base64);
                content.push(json!({ "type": "input_audio", "audio_url": audio_url }));
            }
            Block::Reasoning { .. } | Block::Stored { .. } | Block::Effort(_) => {}
            Block::ToolUse { id, name, input } => {
                flush(&mut content, &mut items);
                let mut item = loading.call(id, name, input);
                items.push(with_fields(&mut item, kept));
            }
            Block::ToolResult {
                call_id,
                content: output,
                ..
            } => {
                flush(&mut content, &mut items);
                items.push(loading.output(call_id, output));
            }
        }
    }

    flush(&mut content, &mut items);

    items
}

/// The item fields a stored signature keeps (`stream::kept`), when it is this adapter's.
fn kept_fields(signature: &str) -> Option<serde_json::Map<String, Value>> {
    match serde_json::from_str(signature) {
        Ok(Value::Object(fields)) => Some(fields),
        _ => None,
    }
}

fn with_fields(item: &mut Value, kept: Option<serde_json::Map<String, Value>>) -> Value {
    if let (Some(fields), Value::Object(item)) = (kept, &mut *item) {
        item.extend(fields);
    }

    item.take()
}

#[cfg(test)]
mod tests;

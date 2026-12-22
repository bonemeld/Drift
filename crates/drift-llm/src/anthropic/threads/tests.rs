use super::*;
use crate::llm::anthropic::{claude_code, request};
use crate::llm::catalog::Reasoning;
use crate::llm::{Block, ChatMessage, Request, Role, ToolSpec};

fn conversation() -> Vec<ChatMessage> {
    vec![
        ChatMessage {
            role: Role::User,
            blocks: vec![Block::Text("hi".into())],
        },
        ChatMessage {
            role: Role::Assistant,
            blocks: vec![
                Block::Reasoning {
                    text: "think".into(),
                    signature: Some("sig".into()),
                    redacted: None,
                },
                Block::Text("Let me look.".into()),
                Block::ToolUse {
                    id: "toolu_1".into(),
                    name: "read".into(),
                    input: json!({ "path": "a" }),
                },
            ],
        },
        ChatMessage {
            role: Role::User,
            blocks: vec![Block::ToolResult {
                call_id: "toolu_1".into(),
                content: "ok".into(),
                is_error: false,
            }],
        },
    ]
}

/// The body a subscription request sends for the first `messages` of the conversation.
fn sent(messages: usize, system: &str) -> Value {
    let request = Request {
        model: "claude-opus-5-6".into(),
        system: system.into(),
        messages: conversation()[..messages].to_vec(),
        tools: vec![ToolSpec {
            name: "read".into(),
            description: "Reads".into(),
            input_schema: json!({ "type": "object" }),
        }],
        max_tokens: 1000,
        reasoning: Some(Reasoning::Effort { level: "high".into() }),
        temperature: None,
        cache_key: None,
        connection: Some("ses_1".into()),
        turn: None,
        effort_marks: Vec::new(),
        claude: Default::default(),
        cache_hour: true,
        cache_conversation: true,
        cache_writes_billed: false,
        deferred_tools: Vec::new(),
        tool_references: Default::default(),
        no_tool_calls: false,
        verbosity: None,
        show_thinking: false,
        top_p: None,
        top_k: None,
        antigravity: None,
        mode: None,
        responses_lite: false,
        context_window: None,
    };
    let mut body = request::body(&request);
    claude_code::transform(&mut body);
    request::cache_for_an_hour(&mut body);

    body
}

/// Streams the reply the conversation's second message records, as the server sends it.
fn replied(threads: &Arc<Threads>, body: &Value, text: &str) {
    let mut recorder = Recorder::new(threads.clone(), "ses_1", body);
    recorder.event("message_start", r#"{"message":{"id":"msg_1"}}"#);
    for chunk in [
        Chunk::ReasoningStart,
        Chunk::ReasoningDelta("think".into()),
        Chunk::TextStart,
        Chunk::TextDelta(text[..4].into()),
        Chunk::TextDelta(text[4..].into()),
        Chunk::ToolUseStart {
            id: "toolu_1".into(),
            name: "mcp_Read".into(),
        },
        Chunk::ToolInputDelta("{}".into()),
    ] {
        recorder.chunk(&chunk);
    }
    recorder.event("message_stop", "{}");
}

#[test]
fn the_next_request_sends_only_what_came_after_the_reply_and_only_once() {
    let threads = Arc::new(Threads::default());
    replied(&threads, &sent(1, "You are Drift."), "Let me look.");

    let next = sent(3, "You are Drift.");
    let continued = threads.continuing("ses_1", &next).expect("the thread goes on");
    assert_eq!(
        continued["thread"],
        json!({ "type": "continue", "previous_message_id": "msg_1" })
    );
    let messages = continued["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["content"][0]["type"], "tool_result");
    assert!(continued.get("tools").is_none());
    let system = continued["system"].as_array().unwrap();
    assert_eq!(system.len(), 1);
    assert!(
        system[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("x-anthropic-billing-header:")
    );
    assert_eq!(continued["output_config"], next["output_config"]);

    assert!(
        threads.continuing("ses_1", &next).is_none(),
        "a reply is continued once"
    );
}

#[test]
fn a_changed_prompt_or_a_reply_told_otherwise_starts_a_new_thread() {
    let threads = Arc::new(Threads::default());
    replied(&threads, &sent(1, "You are Drift."), "Let me look.");
    assert!(
        threads
            .continuing("ses_1", &sent(3, "You are Drift, changed."))
            .is_none()
    );

    replied(&threads, &sent(1, "You are Drift."), "Let me see.");
    assert!(threads.continuing("ses_1", &sent(3, "You are Drift.")).is_none());

    replied(&threads, &sent(1, "You are Drift."), "Let me look.");
    assert!(threads.continuing("other", &sent(3, "You are Drift.")).is_none());
    assert!(
        threads.continuing("ses_1", &sent(1, "You are Drift.")).is_none(),
        "nothing new to send"
    );
}

#[test]
fn a_reply_that_never_completed_is_not_continued() {
    let threads = Arc::new(Threads::default());
    let mut recorder = Recorder::new(threads.clone(), "ses_1", &sent(1, "You are Drift."));
    recorder.event("message_start", r#"{"message":{"id":"msg_1"}}"#);
    recorder.chunk(&Chunk::TextStart);
    assert!(threads.continuing("ses_1", &sent(3, "You are Drift.")).is_none());
}

#[test]
fn only_the_servers_thread_refusals_send_the_conversation_whole() {
    let refused = |status, code: &str| {
        let text =
            json!({ "error": { "type": "invalid_request_error", "message": "x", "details": { "error_code": code } } });
        lost(&crate::llm::anthropic::api_error(status, &text.to_string()))
    };
    assert!(refused(404, "thread_not_found"));
    assert!(refused(400, "thread_already_continued"));
    assert!(refused(400, "thread_fingerprint_mismatch"));
    assert!(!refused(400, "invalid_request"));
}

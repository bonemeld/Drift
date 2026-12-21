//! Responses Lite and freeform calls, as captured from Codex 0.179 running GPT-6.3 Astra.

use super::*;
use crate::llm::openai::stream::StreamState;
use crate::llm::openai::tests::requests::request;
use crate::llm::{Chunk, FREEFORM, StopReason};

fn exec() -> ToolSpec {
    let grammar = json!({ "type": "grammar", "syntax": "lark", "definition": "start: SOURCE\nSOURCE: /[\\s\\S]+/\n" });
    ToolSpec {
        name: "exec".into(),
        description: "Run JavaScript".into(),
        input_schema: json!({
            "type": "object", "properties": { "input": { "type": "string" } }, "required": ["input"], FREEFORM: grammar,
        }),
    }
}

fn astra() -> Request {
    let mut request = request();
    request.model = "gpt-6.3-astra".into();
    request.responses_lite = true;
    request.tools.push(exec());
    request.messages.push(ChatMessage {
        role: Role::Assistant,
        blocks: vec![
            Block::Signed {
                part: Box::new(Block::Text("Running it.".into())),
                signature: json!({ "phase": "commentary" }).to_string(),
            },
            Block::Signed {
                part: Box::new(Block::ToolUse {
                    id: "call_x".into(),
                    name: "exec".into(),
                    input: json!({ "input": "text(1)\n" }),
                }),
                signature: json!({ "encrypted_content": "gAAA" }).to_string(),
            },
        ],
    });
    request.messages.push(ChatMessage {
        role: Role::User,
        blocks: vec![Block::ToolResult {
            call_id: "call_x".into(),
            content: "Script completed\nWall time 0.1 seconds\nOutput:\n1".into(),
            is_error: false,
        }],
    });

    request
}

#[test]
fn lite_carries_tools_and_instructions_as_input_items_as_codex_sends_them() {
    let sent = body(&astra(), true);

    assert!(sent.get("instructions").is_none() && sent.get("tools").is_none());
    let input = sent["input"].as_array().unwrap();
    assert_eq!(input[0]["type"], "additional_tools");
    assert_eq!(input[0]["role"], "developer");
    let functions = &input[0]["tools"][0];
    assert_eq!(
        (functions["type"].as_str(), functions["name"].as_str()),
        (Some("namespace"), Some("functions"))
    );
    assert_eq!(functions["tools"][0]["type"], "function");
    assert_eq!(functions["tools"][1]["type"], "custom");
    assert_eq!(functions["tools"][1]["format"]["syntax"], "lark");
    assert_eq!(
        input[1],
        json!({ "type": "message", "role": "developer", "content": [{ "type": "input_text", "text": "You are Drift." }] })
    );
    assert_eq!(input[2]["role"], "user", "the conversation follows");
    assert_eq!(sent["parallel_tool_calls"], false);
    assert_eq!(sent["tool_choice"], "auto");
    assert_eq!(
        sent["include"],
        json!(["reasoning.encrypted_content", "output.encrypted_content"])
    );
    assert_eq!(
        sent["stream_options"]["reasoning_summary_delivery"],
        "sequential_cutoff"
    );
    assert_eq!(
        sent["client_metadata"]["ws_request_header_x_openai_internal_codex_responses_lite"],
        "true"
    );
}

#[test]
fn an_api_key_gets_the_full_shape_with_the_same_custom_tool() {
    let by_key = body(&astra(), false);
    assert_eq!(
        by_key["instructions"], "You are Drift.",
        "no Lite without a sign-in"
    );
    assert!(by_key.get("client_metadata").is_none() && by_key.get("parallel_tool_calls").is_none());
    assert_eq!(
        by_key["tools"][1]["type"], "custom",
        "a freeform tool is custom on either route"
    );
}

#[test]
fn a_freeform_call_goes_back_as_custom_items_with_what_it_carried() {
    let sent = body(&astra(), true);
    let input = sent["input"].as_array().unwrap();
    let at = |kind: &str| input.iter().find(|item| item["type"] == kind).unwrap();

    assert_eq!(
        at("custom_tool_call"),
        &json!({ "type": "custom_tool_call", "call_id": "call_x", "name": "exec", "input": "text(1)\n",
            "encrypted_content": "gAAA" })
    );
    assert_eq!(
        at("custom_tool_call_output"),
        &json!({ "type": "custom_tool_call_output", "call_id": "call_x",
            "output": "Script completed\nWall time 0.1 seconds\nOutput:\n1" })
    );
    let commentary = input.iter().find(|item| item["phase"] == "commentary").unwrap();
    assert_eq!(commentary["content"][0]["text"], "Running it.");
    assert_eq!(at("function_call")["call_id"], "call_1", "a function call stays one");
}

#[test]
fn a_freeform_call_streams_whole_with_its_encrypted_content_and_a_message_keeps_its_phase() {
    let mut state = StreamState::default();
    let call = json!({ "type": "custom_tool_call", "id": "ctc_1", "call_id": "call_x", "name": "exec", "input": "" });
    let feed = |state: &mut StreamState, event: Value| state.chunks(&event.to_string()).unwrap();

    assert_eq!(
        feed(
            &mut state,
            json!({ "type": "response.output_item.added", "output_index": 0, "item": call })
        ),
        vec![Chunk::ToolUseStart {
            id: "call_x".into(),
            name: "exec".into()
        }]
    );
    let delta = json!({ "type": "response.custom_tool_call_input.delta", "item_id": "ctc_1", "delta": "text" });
    assert_eq!(feed(&mut state, delta), vec![Chunk::Generating]);
    let mut done = call.clone();
    done["input"] = json!("text(1)\n");
    done["encrypted_content"] = json!("gAAA");
    assert_eq!(
        feed(
            &mut state,
            json!({ "type": "response.output_item.done", "output_index": 0, "item": done })
        ),
        vec![
            Chunk::ToolInputDelta(r#"{"input":"text(1)\n"}"#.into()),
            Chunk::PartSignature(r#"{"encrypted_content":"gAAA"}"#.into()),
            Chunk::BlockStop
        ]
    );

    let message = json!({ "type": "message", "id": "msg_1", "role": "assistant", "phase": "final_answer",
        "content": [{ "type": "output_text", "text": "done" }] });
    let chunks = feed(
        &mut state,
        json!({ "type": "response.output_item.done", "output_index": 1, "item": message }),
    );
    assert_eq!(
        chunks[chunks.len() - 2],
        Chunk::PartSignature(r#"{"phase":"final_answer"}"#.into())
    );
    let finished = state.finished(&json!({ "usage": {} }), false);
    assert_eq!(finished.last(), Some(&Chunk::Stop(StopReason::ToolUse)));
}

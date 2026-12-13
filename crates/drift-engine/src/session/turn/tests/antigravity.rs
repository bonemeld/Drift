use serde_json::Value;

use super::*;
use crate::llm::antigravity::testing::{envelope, model_list, offer, signed_in};

/// A session harness signed in to Antigravity, its model list fetched.
async fn signed_in_harness() -> Harness {
    let h = harness().await;
    let credential = signed_in(Some("aicode-consumers"));
    h.engine.credentials.set("google", &credential).unwrap();
    offer(&h.engine.antigravity_models, &model_list());

    h
}

/// A conversation on Claude that read a file, compacted, then went on on Antigravity's Gemini and compacted again.
#[tokio::test]
async fn a_claude_conversation_compacted_then_continued_on_antigravity_reads_as_antigravity_s_own() {
    let h = signed_in_harness().await;
    let workspace = std::path::PathBuf::from(h.engine.store.workspace(&h.session.workspace_id).unwrap().unwrap().path);
    std::fs::write(workspace.join("b.txt"), "blue yellow\n").unwrap();

    h.provider
        .push(tool_call("read", r#"{"path": "b.txt"}"#))
        .push(text("It says blue yellow."))
        .push(text("<summary>\nRead b.txt: blue yellow.\n</summary>"));
    h.engine.submit(&h.session.id, prompt("Read b.txt")).await.unwrap();
    until_idle(&h).await;
    h.engine.start_compaction(&h.session.id, Default::default()).unwrap();
    until_idle(&h).await;

    let neon = drift_types::session::ModelRef {
        provider: "google".into(),
        model: "antigravity-gemini-4-neon".into(),
    };
    h.provider
        .push(text("Blue yellow, as before."))
        .push(text("<summary>\nAnswered from the summary.\n</summary>"));
    let next = Prompt {
        model: Some(neon),
        variant: Some(Some("high".into())),
        ..prompt("What did it say?")
    };
    h.engine.submit(&h.session.id, next).await.unwrap();
    until_idle(&h).await;
    h.engine.start_compaction(&h.session.id, Default::default()).unwrap();
    until_idle(&h).await;

    let requests = h.provider.requests.lock().unwrap().clone();
    let wire: Vec<Value> = requests
        .iter()
        .filter(|request| request.model.starts_with("antigravity-"))
        .map(|request| envelope(request, "aicode-consumers"))
        .collect();
    assert_eq!(wire.len(), 2, "the step on Neon and Neon's compaction");

    // Claude's compaction kept its last turns verbatim; they go on after the summary in Antigravity's words.
    let step = &wire[0];
    let contents = step["request"]["contents"].as_array().unwrap();
    let opening = contents[0]["parts"][0]["text"].as_str().unwrap();
    assert!(
        opening.contains("<summary>\nRead b.txt: blue yellow.\n</summary>"),
        "{opening}"
    );
    let calls: Vec<&Value> = contents
        .iter()
        .flat_map(|content| content["parts"].as_array().unwrap())
        .filter_map(|part| part.get("functionCall"))
        .collect();
    assert!(calls.iter().all(|call| call["name"] == "read_file"), "{calls:?}");
    let asked = contents.last().unwrap()["parts"][0]["text"].as_str().unwrap();
    assert!(
        asked.starts_with("<USER_REQUEST>\nWhat did it say?\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\n"),
        "{asked}"
    );
    assert!(
        asked.ends_with("The user changed setting `Model Selection` from Claude Sonnet 4.5 (latest) to Gemini 4 Neon (High). No need to comment on this change if the user doesn't ask about it. If reporting what model you are, please use a human readable name instead of the exact string.\n</USER_SETTINGS_CHANGE>"),
        "{asked}"
    );
    let labels = &step["request"]["labels"];
    assert_eq!(labels["used_claude"], "true");
    assert_ne!(
        labels["last_step_index"], "1",
        "steps count on from the history before the compaction"
    );

    let compaction = &wire[1];
    assert_eq!(compaction["requestType"], "checkpoint");
    let turns = compaction["request"]["contents"].as_array().unwrap();
    let last = turns.last().unwrap()["parts"][0]["text"].as_str().unwrap();
    assert!(
        last.starts_with("You have been working on the task described above"),
        "{last}"
    );
    assert_eq!(compaction["request"]["generationConfig"]["maxOutputTokens"], 32768);
    let system = compaction["request"]["systemInstruction"]["parts"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        system.starts_with("<identity>\nYou are Antigravity"),
        "the conversation's own prompt"
    );
}

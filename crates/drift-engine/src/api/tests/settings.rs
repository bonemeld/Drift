use super::*;
use crate::session::tasks::{Mode, TaskState};

#[tokio::test]
async fn tasks_are_listed_read_and_stopped_and_background_can_be_turned_off() {
    let harness = harness().await;
    let (_, session_id) = session_with_model(&harness).await;
    let listed = json_response(harness.get(&format!("/sessions/{session_id}/tasks"))).await;
    assert_eq!(listed, json!([]));
    let parent = harness.engine.store.session(&session_id).unwrap().unwrap();
    let new = crate::session::tasks::tests::new_task(&session_id, "c", Mode::Background);
    let task = harness
        .engine
        .store
        .launch_task(new, crate::session::tasks::tests::child(&parent))
        .unwrap()
        .task;

    let read = json_response(harness.get(&format!("/tasks/{}", task.id))).await;
    assert_eq!(
        (read["state"].as_str(), read["mode"].as_str()),
        (Some("queued"), Some("background"))
    );
    let stopped = json_response(harness.post(&format!("/tasks/{}/abort", task.id))).await;
    assert_eq!(stopped["state"], "stopped", "a queued worker never starts");
    assert_eq!(
        harness.engine.store.task(&task.id).unwrap().unwrap().state,
        TaskState::Stopped
    );
    assert_eq!(response_status(harness.get("/tasks/task_nope")).await, 404);

    let settings = json_response(harness.get("/settings")).await;
    assert_eq!(settings["backgroundTasks"], true);
    let off = json_response(
        harness
            .put("/settings")
            .json(&json!({ "autoCompact": true, "backgroundTasks": false })),
    )
    .await;
    assert_eq!(off["backgroundTasks"], false);
    let kept = json_response(harness.put("/settings").json(&json!({ "autoCompact": false }))).await;
    assert_eq!(
        (kept["autoCompact"].as_bool(), kept["backgroundTasks"].as_bool()),
        (Some(false), Some(false)),
        "left out, it stays"
    );
}

#[tokio::test]
async fn tag_limits_are_kept_lowercased_and_a_bad_one_changes_nothing() {
    let harness = harness().await;
    assert_eq!(
        json_response(harness.get("/settings")).await["taskTagLimits"],
        json!({})
    );

    let set = harness
        .put("/settings")
        .json(&json!({ "taskTagLimits": { " GPU ": 3, "merge": 1 } }));
    assert_eq!(
        json_response(set).await["taskTagLimits"],
        json!({ "gpu": 3, "merge": 1 })
    );
    let refused = harness
        .put("/settings")
        .json(&json!({ "autoCompact": false, "taskTagLimits": { "gpu": 0 } }));
    assert_eq!(response_status(refused).await, 400);
    let settings = json_response(harness.get("/settings")).await;
    assert_eq!(
        (
            settings["taskTagLimits"]["gpu"].as_u64(),
            settings["autoCompact"].as_bool()
        ),
        (Some(3), Some(true)),
        "a refused request saves none of it"
    );
}

#[tokio::test]
async fn an_ended_worker_is_listed_with_the_files_it_changed_and_without_its_result() {
    use crate::session::types::{Part, Role, ToolStatus};
    let harness = harness().await;
    let (_, session_id) = session_with_model(&harness).await;
    let store = &harness.engine.store;
    let parent = store.session(&session_id).unwrap().unwrap();
    let new = crate::session::tasks::tests::new_task(&session_id, "c", Mode::Background);
    let launch = store
        .launch_task(new, crate::session::tasks::tests::child(&parent))
        .unwrap();
    let message = store.create_message(&launch.child.id, Role::Assistant, None).unwrap();
    let change = json!({ "fileChanges": [{ "filePath": "C:/w/a.rs", "relativePath": "a.rs", "type": "update",
        "patch": "", "additions": 2, "deletions": 1 }] });
    let add = |name: &str, status| {
        let call = Part::ToolCall {
            call_id: String::new(),
            name: name.into(),
            input: json!({ "path": "C:/w/a.rs" }),
            status,
            title: None,
            output: None,
            metadata: Some(Box::new(serde_json::from_value(change.clone()).unwrap())),
            started_at: Some(1),
            finished_at: None,
        };
        store.add_part(&message.id, &launch.child.id, call).unwrap();
    };
    add("edit", ToolStatus::Done);
    add("write", ToolStatus::Running);
    add("bash", ToolStatus::Done);
    let path = format!("/sessions/{session_id}/tasks");
    assert_eq!(json_response(harness.get(&path)).await[0].get("edits"), None, "running");

    store
        .finish_task(&launch.task.id, TaskState::Replied, "the reply")
        .unwrap();
    let edits = json!([{ "path": "C:/w/a.rs", "additions": 2, "deletions": 1 }]);
    let listed = json_response(harness.get(&path)).await;
    assert_eq!((listed[0].get("result"), &listed[0]["edits"]), (None, &edits));
    let read = json_response(harness.get(&format!("/tasks/{}", launch.task.id))).await;
    assert_eq!((&read["result"], &read["edits"]), (&json!("the reply"), &edits));

    // Read once and kept: a later edit in a resumed transcript belongs to the record that resumed it.
    add("edit", ToolStatus::Done);
    assert_eq!(json_response(harness.get(&path)).await[0]["edits"], edits);
}

#[tokio::test]
async fn base_prompts_are_replaced_for_every_model_or_one_family_and_the_shared_rules_stay() {
    let harness = harness().await;
    let provider = script_replies(&harness, "ok", 3);
    harness
        .put("/providers/anthropic/key")
        .json(&json!({ "key": "k" }))
        .send()
        .await
        .unwrap();
    let (_, session_id) = session_with_model(&harness).await;
    let listed = json_response(harness.get("/prompts")).await;
    let ids: Vec<&str> = listed["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|prompt| prompt["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["all", "codex", "claude", "gemini", "default"]);
    assert!(
        listed["prompts"][2]["default"]
            .as_str()
            .unwrap()
            .starts_with("You are Drift")
            && listed["shared"].as_str().unwrap().contains("<system-reminder>")
    );
    let system = |index: usize| provider.requests.lock().unwrap()[index].system.clone();

    assert_eq!(
        response_status(
            harness
                .put("/prompts/all")
                .json(&json!({ "text": "Every model works my way." }))
        )
        .await,
        200
    );
    submit_and_wait(&harness, &session_id, "one").await;
    assert!(
        system(0).starts_with("Every model works my way.\n\n# Tools") && system(0).contains("<system-reminder>"),
        "{}",
        system(0)
    );

    harness
        .put("/prompts/claude")
        .json(&json!({ "text": "Claude works this way." }))
        .send()
        .await
        .unwrap();
    let sent = |index: usize| format!("{:?}", provider.requests.lock().unwrap()[index].messages);
    submit_and_wait(&harness, &session_id, "two").await;
    assert_eq!(system(1), system(0), "the session's system prompt is frozen");
    assert!(
        sent(1).contains("These instructions changed") && sent(1).contains("Claude works this way."),
        "a family's own wins over the one for every model, and arrives as an update"
    );
    let reset = json_response(harness.delete("/prompts/claude")).await;
    assert!(reset["prompts"][2].get("custom").is_none());
    harness.delete("/prompts/all").send().await.unwrap();
    submit_and_wait(&harness, &session_id, "three").await;
    assert_eq!(system(2), system(0));
    assert!(sent(2).contains("You are Drift"), "reset, Drift's own is back");

    assert_eq!(
        response_status(harness.put("/prompts/claude").json(&json!({ "text": "  " }))).await,
        400
    );
    assert_eq!(
        response_status(harness.put("/prompts/nope").json(&json!({ "text": "x" }))).await,
        404
    );
}

#[tokio::test]
async fn local_ollama_is_listed_before_it_answers_and_its_address_must_be_a_web_address() {
    let harness = harness().await;

    let providers = json_response(harness.get("/providers")).await;
    let ollama = providers
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["id"] == "ollama")
        .expect("local Ollama has a row to set it up from");
    assert_eq!(ollama["name"], "Ollama");

    let server = json_response(harness.get("/providers/ollama/server")).await;
    assert_eq!(server["address"], "http://127.0.0.1:11434");
    assert_eq!(server["defaultAddress"], "http://127.0.0.1:11434");
    assert!(server.get("contextLimit").is_none());

    assert_eq!(response_status(harness.get("/providers/xai/server")).await, 404);
    for typed in ["192.168.1.20:11434", "ftp://nas/ollama", "http://"] {
        let put = harness
            .put("/providers/ollama/server")
            .json(&json!({ "address": typed }));
        assert_eq!(response_status(put).await, 400, "{typed}");
    }
}

#[tokio::test]
async fn language_servers_are_listed_with_how_each_stands_and_an_unknown_one_is_not_installed() {
    let harness = harness().await;
    let servers = json_response(harness.get("/lsp")).await;
    let slang = servers
        .as_array()
        .unwrap()
        .iter()
        .find(|server| server["name"] == "slang")
        .unwrap();
    assert_eq!(
        (slang["source"].as_str(), slang["command"].as_str()),
        (Some("builtin"), Some("slangd"))
    );
    assert!(slang["guide"].as_str().unwrap().starts_with("https://"));

    let refused = harness
        .post("/lsp/install")
        .json(&json!({ "name": "nothing-like-this" }));
    assert_eq!(response_status(refused).await, 422);
}

#[tokio::test]
async fn the_shell_timeout_is_saved_and_an_impossible_one_changes_nothing() {
    let harness = harness().await;
    let default = crate::tool::bash::DEFAULT_TIMEOUT.as_millis() as u64;
    assert_eq!(
        json_response(harness.get("/settings")).await["shellTimeoutMs"],
        json!(default)
    );

    let set = harness.put("/settings").json(&json!({ "shellTimeoutMs": 300_000 }));
    assert_eq!(json_response(set).await["shellTimeoutMs"], 300_000);
    let short = harness.put("/settings").json(&json!({ "shellTimeoutMs": 5_000 }));
    assert_eq!(response_status(short).await, 400);
    assert_eq!(
        harness.engine.shell_timeout(),
        Some(std::time::Duration::from_secs(300))
    );
    assert_eq!(
        harness.engine.saved_shell_timeout(),
        Some(std::time::Duration::from_secs(300)),
        "a restart reads the same limit"
    );

    let none = harness.put("/settings").json(&json!({ "shellTimeoutMs": 0 }));
    assert_eq!(json_response(none).await["shellTimeoutMs"], 0);
    assert_eq!(harness.engine.shell_timeout(), None);
}

#[tokio::test]
async fn an_agents_changes_are_applied_kept_over_a_restart_and_reset() {
    let harness = harness().await;
    let workspace = crate::platform::temp::test_run().join("drift-no-such-workspace");
    let prompt = |engine: &std::sync::Arc<crate::Engine>| {
        let config = engine.workspace_config(&workspace);
        config.agent("plan").expect("a plan agent").prompt.clone()
    };
    let before = prompt(&harness.engine);
    let change = harness
        .put("/agents/plan/override")
        .json(&json!({ "prompt": "Plan briefly." }));
    assert_eq!(json_response(change).await["plan"]["prompt"], "Plan briefly.");
    assert_eq!(prompt(&harness.engine), "Plan briefly.");

    let refused = harness.put("/agents/plan/override").json(&json!({ "tools": [] }));
    assert_eq!(response_status(refused).await, 400);
    assert_eq!(
        json_response(harness.get("/agents/overrides")).await,
        json!({ "plan": { "prompt": "Plan briefly." } }),
        "a refused change saves nothing"
    );

    let options = crate::Options {
        file_credentials: true,
        ..Default::default()
    };
    let reopened = crate::Engine::open_with(&harness.engine.data_dir, options).unwrap();
    assert_eq!(prompt(&reopened), "Plan briefly.");

    assert_eq!(json_response(harness.delete("/agents/plan/override")).await, json!({}));
    assert_eq!(prompt(&harness.engine), before);
}

#[tokio::test]
async fn storage_is_sized_cleaned_and_compacted() {
    let harness = harness().await;
    session_with_model(&harness).await;
    let output = harness.engine.data_dir.join("tool-output/ses_gone");
    std::fs::create_dir_all(&output).unwrap();
    std::fs::write(output.join("out.txt"), vec![0u8; 1000]).unwrap();

    let held = json_response(harness.get("/storage")).await;
    assert_eq!(
        (held["output"].as_i64(), held["threads"].as_i64()),
        (Some(1000), Some(1))
    );
    assert!(held["total"].as_i64().unwrap() >= 1000);
    let cleaned = json_response(harness.post("/storage/clean")).await;
    assert_eq!(cleaned["output"], 1000, "output younger than a week stays");
    let compacted = json_response(harness.post("/storage/compact")).await;
    assert_eq!(compacted["free"], 0);
}

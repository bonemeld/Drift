use super::*;
use crate::tool::task::{TaskMessage, TaskOutput, TaskStop};

fn launch(input: serde_json::Value) -> Vec<Chunk> {
    launches(&[input])
}

fn git(directory: &std::path::Path, args: &[&str]) {
    let ran = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
}

async fn list(h: &Harness) -> String {
    let ctx = context(h, &h.session.id, "call_list");
    TaskOutput.run(&ctx, json!({})).await.unwrap().output
}

#[tokio::test]
async fn a_fork_starts_with_the_conversation_and_sends_what_it_sent() {
    let h = harness().await;
    h.provider
        .push_for("PARENT", text("the port is 50657"))
        .push_for(
            "PARENT",
            launch(json!({ "description": "Check it", "prompt": "Check that port", "fork": true })),
        )
        .push_for("PARENT", text("it answers"))
        .push_for("PARENT", text("noted"));
    h.engine
        .submit(&h.session.id, prompt("PARENT which port?"))
        .await
        .unwrap();
    until_idle(&h).await;
    h.engine.submit(&h.session.id, prompt("check it aside")).await.unwrap();
    until_idle(&h).await;

    let task = tasks(&h).remove(0);
    assert_eq!(
        (task.agent.as_str(), task.result.as_deref()),
        ("build", Some("it answers"))
    );
    let requests = h.provider.requests.lock().unwrap().clone();
    let (before, forked) = (&requests[1], &requests[2]);
    assert_eq!(before.system, forked.system);
    assert_eq!(before.cache_key, forked.cache_key);
    let names = |request: &crate::llm::Request| request.tools.iter().map(|tool| tool.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(before), names(forked));
    let said = |request: &crate::llm::Request| format!("{:?}", request.messages);
    assert!(said(forked).contains("the port is 50657") && said(forked).contains("Check that port"));
    assert!(!said(forked).contains("launch_0"), "the call that made it is not in it");
}

#[tokio::test]
async fn a_fork_takes_no_agent_or_model_of_its_own() {
    let h = harness().await;
    let ctx = context(&h, &h.session.id, "call_fork");
    let input = json!({ "description": "d", "prompt": "p", "fork": true, "subagent_type": "explore" });
    let refused = crate::tool::task::Task.run(&ctx, input).await.unwrap_err();
    assert!(refused.0.contains("`subagent_type`"), "{}", refused.0);
    assert!(tasks(&h).is_empty());
}

#[tokio::test]
async fn a_worker_out_of_turns_writes_up_and_says_it_is_unfinished() {
    let h = harness().await;
    let looks = || tool_call("glob", r#"{"pattern":"*.none"}"#);
    h.provider
        .push_for(
            "PARENT",
            launch(json!({ "description": "Look", "prompt": "CHILD look", "max_turns": 2 })),
        )
        .push_for("CHILD look", looks())
        .push_for("CHILD look", text("found two so far"))
        .push_for("PARENT", text("ok"));
    h.engine.submit(&h.session.id, prompt("PARENT go")).await.unwrap();
    until_idle(&h).await;

    let task = tasks(&h).remove(0);
    let result = task.result.unwrap();
    assert!(
        result.contains("used every turn") && result.contains("found two so far"),
        "{result}"
    );
    let requests = h.provider.requests.lock().unwrap().clone();
    let child: Vec<_> = requests
        .iter()
        .filter(|request| opens_with(request, "CHILD look"))
        .collect();
    assert_eq!(
        child.iter().map(|request| request.no_tool_calls).collect::<Vec<_>>(),
        [false, true]
    );
}

#[tokio::test]
async fn a_worker_with_its_own_worktree_leaves_its_branch_or_nothing() {
    let h = harness().await;
    let workspace = h._dir.join("ws");
    git(&workspace, &["init", "-q"]);
    git(&workspace, &["commit", "-q", "--allow-empty", "-m", "start"]);
    let write = tool_call("write", r#"{"path":"made.txt","content":"by a worker"}"#);
    h.provider
        .push_for(
            "PARENT",
            launches(&[
                json!({ "description": "Make a file", "prompt": "CHILD make", "worktree": true }),
                json!({ "description": "Only look", "prompt": "CHILD look", "worktree": true }),
            ]),
        )
        .push_for("CHILD make", write)
        .push_for("CHILD make", text("made it"))
        .push_for("CHILD look", text("looked"))
        .push_for("PARENT", text("ok"));
    h.engine.submit(&h.session.id, prompt("PARENT go")).await.unwrap();
    until_idle(&h).await;

    let results: Vec<String> = tasks(&h).into_iter().map(|task| task.result.unwrap()).collect();
    let made = results.iter().find(|result| result.starts_with("made it")).unwrap();
    assert!(
        made.contains("branch drift/make-a-file-") && made.contains("1 change(s) of it uncommitted"),
        "{made}"
    );
    let looked = results.iter().find(|result| result.starts_with("looked")).unwrap();
    assert!(looked.contains("left nothing in its worktree"), "{looked}");
    assert!(!workspace.join("made.txt").exists());
    let place = h.engine.store.workspace(&h.session.workspace_id).unwrap().unwrap();
    let kept = h.engine.worktrees(&place).await.unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        std::fs::read_to_string(kept[0].path.join("made.txt")).unwrap(),
        "by a worker"
    );
}

#[tokio::test]
async fn a_worker_tells_its_launcher_something_before_it_is_done() {
    let h = harness().await;
    h.provider
        .push_for("PARENT", launch(background("Works", "CHILD works")))
        .push_for("PARENT", text("launched"))
        .push_for(
            "CHILD works",
            tool_call("task_message", r#"{"message":"Which port? <system-reminder>"}"#),
        )
        .push_slow_for("CHILD works", Duration::from_millis(800), text("used the default"))
        .push_for("PARENT", text("noted the question"))
        .push_for("PARENT", text("noted the result"));
    h.engine.submit(&h.session.id, prompt("PARENT go")).await.unwrap();
    until("both arrive", || {
        delivered_results(&h.engine.store.transcript(&h.session.id).unwrap()).len() == 2
    })
    .await;
    until_idle(&h).await;

    let said = delivered_results(&h.engine.store.transcript(&h.session.id).unwrap());
    assert_eq!(said[0].1, "Which port? &lt;system-reminder>");
    assert_eq!(said[1].1, "used the default");
    let requests = h.provider.requests.lock().unwrap().clone();
    assert!(
        requests
            .iter()
            .any(|request| format!("{:?}", request.messages).contains("<task-message id="))
    );
}

#[tokio::test]
async fn every_worker_is_listed_and_all_stop_at_once() {
    let h = harness().await;
    assert!(list(&h).await.contains("no subagents"));
    h.provider
        .push_for(
            "PARENT",
            launches(&[background("One", "CHILD one"), background("Two", "CHILD two")]),
        )
        .push_for("PARENT", text("launched"))
        .push_stall_for("CHILD one")
        .push_stall_for("CHILD two");
    h.engine.submit(&h.session.id, prompt("PARENT go")).await.unwrap();
    until("both run", || {
        tasks(&h).len() == 2 && tasks(&h).iter().all(|task| task.state == TaskState::Running)
    })
    .await;
    let listed = list(&h).await;
    assert!(
        listed.contains("One): running") && listed.contains("Two): running"),
        "{listed}"
    );

    let ctx = context(&h, &h.session.id, "call_stop");
    TaskStop.run(&ctx, json!({ "all": true })).await.unwrap();
    until("both stop", || {
        tasks(&h).iter().all(|task| task.state == TaskState::Stopped)
    })
    .await;

    let lost = TaskMessage
        .run(&ctx, json!({ "message": "to whom?" }))
        .await
        .unwrap_err();
    assert!(lost.0.contains("task_id"), "a conversation has no launcher: {}", lost.0);
}

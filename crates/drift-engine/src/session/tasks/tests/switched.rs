//! Workers named as another model of the same conversation knew them: a conversation that went from Antigravity's
//! Gemini to Claude, or back, still stops, reads, messages and continues the subagents it started.

use super::*;
use crate::llm::antigravity::{conversation_id, run_by, translated};
use crate::tool::task::{Task, TaskOutput, TaskStop};

/// Runs a call as Antigravity's model makes it.
async fn gemini(h: &Harness, call_id: &str, name: &str, args: serde_json::Value) -> Result<String, String> {
    let tool = h.engine.tools.get(run_by(name).unwrap_or(name)).unwrap();
    let ctx = context(h, &h.session.id, call_id);
    let ran = match run_by(name) {
        Some(_) => crate::tool::antigravity::run(tool.as_ref(), &ctx, &translated(name, &args))
            .await
            .unwrap(),
        None => tool.run(&ctx, args).await,
    };

    ran.map(|output| output.output).map_err(|error| error.0)
}

async fn replied(h: &Harness, count: usize) {
    until("every run replied", || {
        tasks(h).len() == count && tasks(h).iter().all(|task| task.state == TaskState::Replied)
    })
    .await;
}

#[tokio::test]
async fn claude_continues_reads_and_stops_a_subagent_by_the_id_gemini_gave_it() {
    let h = harness().await;
    with_model(&h);
    h.provider.push_for("CHILD find", text("found it")).push_slow_for(
        "CHILD find",
        Duration::from_millis(3000),
        text("found more"),
    );
    let started = gemini(
        &h,
        "call_start",
        "invoke_subagent",
        json!({ "TypeName": "self", "Role": "Finder", "Prompt": "CHILD find" }),
    )
    .await
    .unwrap();
    replied(&h, 1).await;
    let first = tasks(&h).remove(0);
    let id = conversation_id(&first.session_id);
    assert!(started.contains(&id), "{started}");

    let read = TaskOutput
        .run(&context(&h, &h.session.id, "call_read"), json!({ "task_id": id }))
        .await
        .unwrap();
    assert_eq!(read.metadata.task_id.as_deref(), Some(first.id.as_str()));

    let more = json!({ "task_id": id, "description": "Finder", "prompt": "CHILD more", "run_in_background": true });
    Task.run(&context(&h, &h.session.id, "call_more"), more.clone())
        .await
        .unwrap();
    let second = tasks(&h).remove(1);
    assert_eq!(second.session_id, first.session_id, "the same conversation goes on");

    until("it runs again", || tasks(&h)[1].state == TaskState::Running).await;
    let refused = Task
        .run(&context(&h, &h.session.id, "call_again"), more)
        .await
        .unwrap_err();
    assert!(
        refused.0.contains("still running: tell it more with task_message"),
        "{}",
        refused.0
    );
    // The first run's id means the subagent, which is now at its second.
    let stopped = TaskStop
        .run(&context(&h, &h.session.id, "call_stop"), json!({ "task_id": first.id }))
        .await
        .unwrap();
    assert_eq!(stopped.output, format!("Stopping {}.", second.id));
    until("it stopped", || tasks(&h)[1].state == TaskState::Stopped).await;
}

#[tokio::test]
async fn gemini_messages_an_ended_subagent_claude_started_and_it_goes_on() {
    let h = harness().await;
    with_model(&h);
    h.provider
        .push_for("CHILD find", text("found it"))
        .push_for("CHILD find", text("found more"));
    let start = json!({ "description": "Finder", "prompt": "CHILD find", "run_in_background": true });
    Task.run(&context(&h, &h.session.id, "call_start"), start)
        .await
        .unwrap();
    replied(&h, 1).await;
    let first = tasks(&h).remove(0);

    let args = json!({ "Recipient": first.id, "Message": "CHILD look again" });
    let sent = gemini(&h, "call_message", "send_message", args).await.unwrap();
    assert_eq!(sent, format!("Message sent to \"{}\".", first.id));
    replied(&h, 2).await;
    let second = tasks(&h).remove(1);
    assert_eq!(second.session_id, first.session_id);
    assert_eq!(second.mode, Mode::Background);
    assert_eq!(second.result.as_deref(), Some("found more"));

    let nobody = json!({ "Recipient": "nobody", "Message": "Hello" });
    let refused = gemini(&h, "call_nobody", "send_message", nobody).await.unwrap_err();
    assert_eq!(refused, "no subagent with conversation id \"nobody\"");
}

#[tokio::test]
async fn gemini_kills_a_subagent_by_either_id_or_all_of_them() {
    let h = harness().await;
    with_model(&h);
    for index in 0..4 {
        h.provider
            .push_slow_for("CHILD wait", Duration::from_secs(20), text("too late"));
        let start = json!({ "description": "Slow", "prompt": "CHILD wait", "run_in_background": true });
        Task.run(&context(&h, &h.session.id, &format!("call_{index}")), start)
            .await
            .unwrap();
    }
    let started = tasks(&h);

    let ids = json!([started[0].id, conversation_id(&started[1].session_id)]);
    let some = gemini(
        &h,
        "call_kill",
        "manage_subagents",
        json!({ "Action": "kill", "ConversationIds": ids }),
    )
    .await;
    assert_eq!(some.unwrap(), "Killed 2 subagent(s).");
    let unknown = json!({ "Action": "kill", "ConversationIds": [started[2].id, "nobody"] });
    let refused = gemini(&h, "call_unknown", "manage_subagents", unknown)
        .await
        .unwrap_err();
    assert_eq!(refused, "no subagent with conversation id \"nobody\"");

    until("two ended", || {
        tasks(&h).iter().filter(|task| task.state.is_terminal()).count() == 2
    })
    .await;
    let rest = gemini(&h, "call_all", "manage_subagents", json!({ "Action": "kill_all" })).await;
    assert_eq!(rest.unwrap(), "Killed 2 subagent(s).");
    until("all ended", || tasks(&h).iter().all(|task| task.state.is_terminal())).await;
}

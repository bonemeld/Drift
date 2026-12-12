//! Antigravity's tools run on Drift's, with what Antigravity's model expects of each: its limits, its refusals and
//! its result text, as captured from Antigravity 2.40. A call arrives translated (`llm::antigravity::calls`), so the
//! Drift tool it names has already asked its permissions; this runs it.

use std::time::Instant;

use serde_json::{Value, json};

use super::{Context, Output, Tool, ToolError};
use crate::llm::antigravity::original;

mod agents;
mod files;
mod natives;
mod tasks;

pub(crate) use natives::{NAMES, all as natives};

/// Runs a call Antigravity's model made, or `None` when `input` is Drift's own.
pub(crate) async fn run(tool: &dyn Tool, ctx: &Context, input: &Value) -> Option<Result<Output, ToolError>> {
    let (name, args) = original(input)?;
    let args = args.clone();
    let result = match name {
        "read_file" => files::read(tool, ctx, input, &args).await,
        "write_file" => files::write(tool, ctx, input, &args).await,
        "edit_file" => files::edit(tool, ctx, input, &args).await,
        "run_command" => tasks::command(tool, ctx, input).await,
        "manage_task" => tasks::manage(tool, ctx, input, &args).await,
        "send_message" => agents::message(tool, ctx, input, &args).await,
        "invoke_subagent" => agents::invoke(tool, ctx, input, &args).await,
        "update_steps" => tool.run(ctx, input.clone()).await.map(|done| saying(done, "OK")),
        "ask_question" => ask(tool, ctx, input).await,
        _ => tool.run(ctx, input.clone()).await,
    };

    Some(result)
}

/// Drift's result with Antigravity's text in place of its own.
fn saying(mut done: Output, text: impl Into<String>) -> Output {
    done.output = text.into();
    done
}

/// The answers as Antigravity reports them: how long the user took, then each answer in order.
async fn ask(tool: &dyn Tool, ctx: &Context, input: &Value) -> Result<Output, ToolError> {
    let asked = Instant::now();
    let answered = tool.run(ctx, input.clone()).await?;
    let mut lines = vec![format!("Duration: {}s", asked.elapsed().as_secs())];
    let answers = answered.metadata.answers.clone().unwrap_or_default();
    lines.extend(
        answers
            .iter()
            .enumerate()
            .map(|(index, picked)| format!("A{}: {}", index + 1, picked.join(", "))),
    );

    Ok(saying(answered, lines.join("\n")))
}

/// A path as the `file:///` address Antigravity names logs and transcripts by.
fn file_uri(path: &std::path::Path) -> String {
    crate::llm::antigravity::file_uri(&path.to_string_lossy())
}

/// A time as Antigravity writes it: UTC to the second.
fn utc(ms: i64) -> String {
    let at = time::OffsetDateTime::from_unix_timestamp(ms / 1000).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    at.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// A list of records as Antigravity's tools print one: compact JSON.
fn listed(records: &[Value]) -> String {
    json!(records).to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::tool::tests::Sandbox;

    /// Runs one of Antigravity's calls as the session would: translated, then on the Drift tool it names.
    async fn call(sandbox: &Sandbox, name: &str, args: Value) -> Result<String, String> {
        let input = crate::llm::antigravity::translated(name, &args);
        let drift = crate::llm::antigravity::run_by(name).unwrap_or(name);
        let tool = sandbox.ctx.engine.tools.get(drift).unwrap();
        match super::run(tool.as_ref(), &sandbox.ctx, &input).await.unwrap() {
            Ok(output) => Ok(output.output),
            Err(error) => Err(error.0),
        }
    }

    #[tokio::test]
    async fn files_are_written_and_edited_with_antigravity_s_rules_and_words() {
        let sandbox = Sandbox::new("antigravity-files");
        let path = sandbox.ctx.workspace.join("a.txt");
        let shown = path.to_string_lossy().into_owned();

        let created = call(
            &sandbox,
            "write_file",
            json!({ "Path": shown, "Content": "alpha\nbeta" }),
        )
        .await;
        assert_eq!(created.unwrap(), "Created file.");
        let refused = call(&sandbox, "write_file", json!({ "Path": shown, "Content": "x" })).await;
        assert!(refused.unwrap_err().ends_with("already exists. To overwrite it, retry with Overwrite=true. To edit it, view its contents first and use a code edit tool. Otherwise, choose a different file name"));
        call(
            &sandbox,
            "write_file",
            json!({ "Path": shown, "Content": "gamma", "Append": true }),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "alpha\nbeta\ngamma");

        let one = call(
            &sandbox,
            "edit_file",
            json!({ "Path": shown, "Target": "alpha", "Replacement": "ALPHA" }),
        )
        .await;
        assert_eq!(
            one.unwrap(),
            format!("Made 1 replacement in {shown} starting at line 1 (+1/-1 lines).")
        );
        let both = json!({ "Path": shown, "Edits": [
            { "Target": "beta", "Replacement": "BETA" },
            { "Target": "gamma", "Replacement": "GAMMA" },
        ] });
        let applied = call(&sandbox, "edit_file", both).await.unwrap();
        assert_eq!(
            applied,
            format!("Applied 2 edits (2 replacements) in {shown} (+2/-2 lines).")
        );

        let read = call(&sandbox, "read_file", json!({ "Path": shown })).await.unwrap();
        assert_eq!(
            read,
            "Showing lines 1-3 of 3\n1: ALPHA\n2: BETA\n3: GAMMA\n(no newline at end of file)"
        );
        let missing = call(&sandbox, "read_file", json!({ "Path": format!("{shown}.none") })).await;
        assert_eq!(missing.unwrap_err(), "file does not exist");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_command_runs_in_windows_powershell_and_reports_as_antigravity_s_do() {
        let sandbox = Sandbox::new("antigravity-command");
        let args =
            json!({ "CommandLine": "Write-Output hi; exit 3", "WaitMsBeforeAsync": 5000, "toolSummary": "Say hi" });

        let ran = call(&sandbox, "run_command", args).await.unwrap();
        assert_eq!(ran, "Command exited with code 3.\n\nCommand output:\nhi\r\n");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_subagent_waits_on_its_command_that_outlives_the_wait_as_antigravity_s_agents_are_woken() {
        let mut sandbox = Sandbox::new("antigravity-subagent-command");
        let engine = sandbox.ctx.engine.clone();
        let workspace = engine
            .store
            .add_workspace(&sandbox.ctx.workspace.to_string_lossy(), "ws", "")
            .unwrap();
        let hidden = engine
            .store
            .create_session(crate::store::NewSession {
                workspace_id: &workspace.id,
                parent_id: None,
                visibility: crate::session::types::Visibility::Hidden,
                title: "Worker",
                agent: "general",
                model: None,
            })
            .unwrap();
        sandbox.ctx.session_id = hidden.id.clone();
        let args = json!({ "CommandLine": "Start-Sleep 30", "WaitMsBeforeAsync": 500, "toolSummary": "Sleep" });

        let ran = call(&sandbox, "run_command", args).await.unwrap();
        let schedule = engine.tools.get("schedule").unwrap();
        let timer = schedule
            .run(&sandbox.ctx, json!({ "DurationSeconds": 30, "Prompt": "Check" }))
            .await
            .unwrap();

        assert!(ran.starts_with("Tool is running as a background task"), "{ran}");
        assert!(
            timer.output.starts_with("Tool is running as a background task"),
            "{}",
            timer.output
        );
        let processes = engine.processes.of(&hidden.id);
        assert_eq!(processes.len(), 2);
        assert!(
            processes.iter().all(|handle| handle.wake),
            "both wake the subagent when they end"
        );
        engine.processes.stop_session(&hidden.id);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_command_s_reminder_and_a_timer_waiting_on_it_end_unsaid_when_it_ends() {
        let sandbox = Sandbox::new("antigravity-reminder");
        let engine = sandbox.ctx.engine.clone();
        let args = json!({
            "CommandLine": "Start-Sleep 3",
            "WaitMsBeforeAsync": 500,
            "NotificationTimeoutSeconds": 60,
            "toolSummary": "Sleep",
        });
        let ran = call(&sandbox, "run_command", args).await.unwrap();
        let process = ran["Tool is running as a background task with task id: ".len()..]
            .lines()
            .next()
            .unwrap()
            .to_string();
        let schedule = engine.tools.get("schedule").unwrap();
        let waits = json!({ "DurationSeconds": 60, "Prompt": "Check", "TimerCondition": process });
        schedule.run(&sandbox.ctx, waits).await.unwrap();
        let unknown = json!({ "DurationSeconds": 60, "Prompt": "Check", "TimerCondition": "conv/task-9" });
        let refused = schedule.run(&sandbox.ctx, unknown).await.unwrap_err();

        assert!(
            refused.0.starts_with("invalid TimerCondition \"conv/task-9\": must be"),
            "{}",
            refused.0
        );
        let listed = call(&sandbox, "manage_task", json!({ "Action": "list" }))
            .await
            .unwrap();
        assert!(
            listed.starts_with("You have 2 background task(s)"),
            "the command and the timer, not the reminder: {listed}"
        );
        let handles = engine.processes.of(&sandbox.ctx.session_id);
        assert_eq!(handles.len(), 3);
        for _ in 0..200 {
            if handles.iter().all(|handle| handle.exit().is_some()) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let command = handles.iter().find(|handle| handle.id == process).unwrap();
        assert_eq!(command.exit(), Some(crate::background::Exit::Code(0)));
        assert!(
            handles
                .iter()
                .filter(|handle| handle.id != process)
                .all(|handle| handle.exit() == Some(crate::background::Exit::Stopped) && handle.reported()),
            "the reminder and the timer end with it, unsaid"
        );
    }
}

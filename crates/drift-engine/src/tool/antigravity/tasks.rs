//! `run_command` and `manage_task`: Drift's shell and background processes, reported as Antigravity's background tasks
//! are. Results name Drift's process ids; the request names each as Antigravity does (`llm::antigravity::calls`).

use serde_json::{Value, json};

use super::{file_uri, listed, saying, utc};
use crate::background::ProcessRecord;
use crate::tool::{Context, Output, Tool, ToolError};

/// Runs the command in Windows PowerShell; one still running after `WaitMsBeforeAsync` carries on in the background,
/// and with `NotificationTimeoutSeconds` the conversation is told if it still runs that long after.
pub(super) async fn command(tool: &dyn Tool, ctx: &Context, input: &Value) -> Result<Output, ToolError> {
    let done = tool.run(ctx, input.clone()).await?;
    let text = match (&done.metadata.process_id, done.metadata.exit) {
        (Some(process), None) => {
            remind(ctx, input, process).await?;
            started(ctx, process)
        }
        (_, Some(code)) => format!("Command exited with code {code}.\n\nCommand output:\n{}", done.output),
        (None, None) => done.output.clone(),
    };

    Ok(saying(done, text))
}

/// A timer telling the conversation the command still runs `NotificationTimeoutSeconds` on, ending unsaid with it.
async fn remind(ctx: &Context, input: &Value, process: &str) -> Result<(), ToolError> {
    let Some((_, args)) = crate::llm::antigravity::original(input) else {
        return Ok(());
    };
    let Some(seconds) = args["NotificationTimeoutSeconds"]
        .as_u64()
        .filter(|seconds| *seconds > 0)
    else {
        return Ok(());
    };
    let command = args["CommandLine"].as_str().unwrap_or_default();
    let marker = format!("{} {process}", crate::llm::antigravity::STILL_RUNNING);
    let told = format!("Background command is still running after {seconds}s: {command}");
    // Marked as Antigravity's so it waits in the same shell its timers do.
    let original = json!({ "name": "schedule", "args": {} });
    super::natives::timer(ctx, seconds, &marker, &told, original, Some(process.to_string())).await?;

    Ok(())
}

/// What a call that started a background command answers.
pub(super) fn started(ctx: &Context, process: &str) -> String {
    let log = ctx
        .engine
        .processes
        .get(process)
        .map(|handle| file_uri(std::path::Path::new(&handle.record().log)))
        .unwrap_or_default();

    format!("Tool is running as a background task with task id: {process}\nTask logs are available at: {log}")
}

/// `list`, `status`, `kill` and `send_input` on the conversation's background commands.
pub(super) async fn manage(tool: &dyn Tool, ctx: &Context, input: &Value, args: &Value) -> Result<Output, ToolError> {
    let id = input["id"].as_str().unwrap_or_default();
    let named = || {
        ctx.engine
            .processes
            .get(id)
            .filter(|handle| handle.session_id == ctx.session_id)
            .ok_or_else(|| ToolError(format!("task \"{id}\" not found")))
    };
    let text = match args["Action"].as_str().unwrap_or("list") {
        "status" => {
            let record = named()?.record();
            let state = if record.ended_at.is_some() {
                "FINISHED"
            } else {
                "RUNNING"
            };
            format!(
                "Task: {id}\nStatus: {state}\nLog: {}\n",
                file_uri(std::path::Path::new(&record.log))
            )
        }
        "kill" => {
            named()?.stop();
            format!("Task \"{id}\" cancelled.")
        }
        "send_input" => {
            named()?;
            tool.run(ctx, json!({ "action": "input", "id": id, "text": args["Input"] }))
                .await?;
            format!("Input sent to task \"{id}\".")
        }
        _ => running(ctx),
    };

    Ok(Output::new("manage_task", text))
}

fn running(ctx: &Context) -> String {
    let mut records: Vec<ProcessRecord> = ctx
        .engine
        .processes
        .of(&ctx.session_id)
        .iter()
        .map(|handle| handle.record())
        .filter(|record| record.ended_at.is_none())
        // A command's reminder is no task of the model's.
        .filter(|record| !record.command.contains(crate::llm::antigravity::STILL_RUNNING))
        .collect();
    records.sort_by_key(|record| record.started_at);
    let listed_tasks: Vec<Value> = records
        .iter()
        .map(|record| {
            json!({
                "taskId": record.id,
                "toolName": "run_command",
                "toolSummary": record.description,
                "description": record.command,
                "startTime": utc(record.started_at),
                "logUri": file_uri(std::path::Path::new(&record.log)),
            })
        })
        .collect();

    format!(
        "You have {} background task(s) currently running:\n{}",
        listed_tasks.len(),
        listed(&listed_tasks)
    )
}

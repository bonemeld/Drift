//! `run_command` and `manage_task`: Drift's shell and background processes, named and reported as Antigravity's
//! background tasks are (`{conversation}/task-{n}`, its n-th command in the background).

use std::sync::Arc;

use serde_json::{Value, json};

use super::{file_uri, listed, saying, utc};
use crate::background::Handle;
use crate::llm::antigravity::conversation_id;
use crate::tool::{Context, Output, Tool, ToolError};

/// Runs the command in Windows PowerShell; one still running after `WaitMsBeforeAsync` carries on in the background.
pub(super) async fn command(tool: &dyn Tool, ctx: &Context, input: &Value) -> Result<Output, ToolError> {
    let done = tool.run(ctx, input.clone()).await?;
    let text = match (&done.metadata.process_id, done.metadata.exit) {
        (Some(process), None) => started(ctx, process),
        (_, Some(code)) => format!("Command exited with code {code}.\n\nCommand output:\n{}", done.output),
        (None, None) => done.output.clone(),
    };

    Ok(saying(done, text))
}

/// The Antigravity task id of one of the conversation's background commands.
pub(super) fn task_id(ctx: &Context, process: &str) -> Option<String> {
    numbered(ctx)
        .into_iter()
        .find(|(_, handle)| handle.id == process)
        .map(|(task, _)| task)
}

fn started(ctx: &Context, process: &str) -> String {
    let Some((task, handle)) = numbered(ctx).into_iter().find(|(_, handle)| handle.id == process) else {
        return format!("Tool is running as a background task with task id: {process}");
    };

    format!(
        "Tool is running as a background task with task id: {task}\nTask logs are available at: {}",
        file_uri(std::path::Path::new(&handle.record().log))
    )
}

/// The conversation's background commands by their Antigravity task ids, oldest first.
fn numbered(ctx: &Context) -> Vec<(String, Arc<Handle>)> {
    let mut handles = ctx.engine.processes.of(&ctx.session_id);
    handles.sort_by_key(|handle| handle.started_at);
    let conversation = conversation_id(&ctx.session_id);

    handles
        .into_iter()
        .enumerate()
        .map(|(index, handle)| (format!("{conversation}/task-{}", index + 1), handle))
        .collect()
}

/// `list`, `status`, `kill` and `send_input` on the conversation's background commands.
pub(super) async fn manage(tool: &dyn Tool, ctx: &Context, args: &Value) -> Result<Output, ToolError> {
    let tasks = numbered(ctx);
    let named = || {
        let id = args["TaskId"].as_str().unwrap_or_default();
        tasks
            .iter()
            .find(|(task, _)| task == id)
            .ok_or_else(|| ToolError(format!("task \"{id}\" not found")))
    };
    let text = match args["Action"].as_str().unwrap_or("list") {
        "status" => {
            let (task, handle) = named()?;
            let record = handle.record();
            let state = if record.ended_at.is_some() {
                "FINISHED"
            } else {
                "RUNNING"
            };
            format!(
                "Task: {task}\nStatus: {state}\nLog: {}\n",
                file_uri(std::path::Path::new(&record.log))
            )
        }
        "kill" => {
            let (task, handle) = named()?;
            handle.stop();
            format!("Task \"{task}\" cancelled.")
        }
        "send_input" => {
            let (task, handle) = named()?;
            let typed = json!({ "action": "input", "id": handle.id, "text": args["Input"] });
            tool.run(ctx, typed).await?;
            format!("Input sent to task \"{task}\".")
        }
        _ => running(&tasks),
    };

    Ok(Output::new("manage_task", text))
}

fn running(tasks: &[(String, Arc<Handle>)]) -> String {
    let records: Vec<Value> = tasks
        .iter()
        .map(|(task, handle)| (task, handle.record()))
        .filter(|(_, record)| record.ended_at.is_none())
        .map(|(task, record)| {
            json!({
                "taskId": task,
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
        records.len(),
        listed(&records)
    )
}

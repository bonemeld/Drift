//! Where a worker's conversation begins: afresh, as an earlier worker going on, or as a copy of this conversation;
//! and in this folder or in a worktree of its own.

use std::fmt::Write as _;

use serde_json::Value;

use super::super::bash::Bash;
use super::super::worktree::Create;
use super::{Context, ToolError, required_str};
use crate::event::Event;
use crate::session::tasks::{Mode, TaskRecord};
use crate::session::types::{ModelRef, Session, Visibility};
use crate::store::{Launch, NewSession, NewTask};

/// The worker a call asks for.
pub(super) struct Job<'a> {
    parent: &'a Session,
    description: &'a str,
    agent: String,
    title: String,
    /// It begins as a copy of this conversation.
    fork: bool,
    pub mode: Mode,
    reason: &'static str,
    pub model: Option<ModelRef>,
    pub variant: Option<Option<String>>,
    workdir: Option<String>,
    turns: Option<u32>,
    tags: Vec<String>,
}

/// Reads what `input` asks for, refusing what cannot be had. A `resumed` subagent stays the agent it was, whatever
/// the call names.
pub(super) fn job<'a>(
    ctx: &Context,
    input: &'a Value,
    parent: &'a Session,
    resumed: Option<&TaskRecord>,
) -> Result<Job<'a>, ToolError> {
    let description = required_str(input, "description")?;
    let fork = asked_fork(input)?;
    let agent = match resumed {
        Some(earlier) => earlier.agent.clone(),
        None if fork => parent.agent.clone(),
        None => input["subagent_type"].as_str().unwrap_or("general").to_string(),
    };
    let (mode, reason) = super::launch_mode(ctx, input, &agent)?;
    let (model, variant) = match fork {
        true => (parent.model.clone(), Some(parent.variant.clone())),
        false => (
            super::worker_model(ctx, input, &agent, parent)?,
            super::effort(&ctx.config, &agent, input, &parent.variant),
        ),
    };

    Ok(Job {
        parent,
        description,
        title: format!("{description} (@{agent} subagent)"),
        agent,
        fork,
        mode,
        reason,
        model,
        variant,
        workdir: super::asked_workdir(ctx, input)?,
        turns: super::asked_turns(input)?,
        tags: super::asked_tags(input),
    })
}

/// Whether the call asks for a copy of this conversation, which leaves nothing else about the worker to choose.
fn asked_fork(input: &Value) -> Result<bool, ToolError> {
    let fork = input["fork"].as_bool().unwrap_or(false);
    let clash = ["task_id", "subagent_type", "model", "effort"]
        .into_iter()
        .find(|name| input[*name].as_str().is_some_and(|given| !given.trim().is_empty()));
    match clash {
        Some(name) if fork => Err(ToolError(format!(
            "`fork` starts a copy of this conversation with its agent and model, so `{name}` cannot be given with it"
        ))),
        _ => Ok(fork),
    }
}

/// Records the launch and the conversation it runs in.
pub(super) fn launch(
    ctx: &Context,
    job: &Job,
    resumed: Option<&TaskRecord>,
    generation: i64,
) -> Result<Launch, ToolError> {
    let store = &ctx.engine.store;
    let new = NewTask {
        parent_session_id: &job.parent.id,
        call_id: &ctx.call_id,
        description: job.description,
        agent: &job.agent,
        mode: job.mode,
        reason: job.reason,
        generation,
        tags: &job.tags,
    };
    if let Some(earlier) = resumed {
        return Ok(store.resume_task(new, &earlier.session_id, &job.title)?);
    }
    let child = NewSession {
        workspace_id: &job.parent.workspace_id,
        parent_id: Some(&job.parent.id),
        visibility: Visibility::Hidden,
        title: &job.title,
        agent: &job.agent,
        model: job.model.as_ref(),
    };
    if !job.fork {
        return Ok(store.launch_task(new, child)?);
    }
    // The reply making this call is still open, so the copy ends before it.
    let through = store
        .message_before(&job.parent.id, &ctx.message_id)?
        .ok_or_else(|| ToolError("there is nothing in this conversation to copy yet".into()))?;
    let copy = store
        .fork_session(&job.parent.id, child, &through, Some(&through))?
        .ok_or_else(|| ToolError("this conversation changed while it was copied; try again".into()))?;

    Ok(store.resume_task(new, &copy.id, &job.title)?)
}

/// Puts the worker where it is to work, with the turns and permissions it has, and says it is there.
pub(super) fn place(
    ctx: &Context,
    job: &Job,
    mut child: Session,
    copy: Option<&OwnCopy>,
    fresh: bool,
) -> Result<(), ToolError> {
    let engine = &ctx.engine;
    if let Some(workdir) = &job.workdir {
        engine.store.set_session_workdir(&child.id, workdir)?;
        child.workdir = Some(workdir.clone());
    }
    if let Some(copy) = copy {
        engine.store.set_session_worktree(&child.id, Some(&copy.name))?;
        child.worktree = Some(copy.name.clone());
    }
    engine.workers.allow_turns(&child.id, job.turns);
    engine.permissions.inherit(&child.id, &job.parent.id);
    engine.hub.publish(match fresh {
        true => Event::SessionCreated { session: child },
        false => Event::SessionUpdated { session: child },
    });
    Ok(())
}

/// A worktree made for this call's worker, and what the project's setup commands said.
pub(super) struct OwnCopy {
    pub name: String,
    pub said: String,
}

pub(super) fn asks_own_copy(input: &Value) -> bool {
    input["worktree"].as_bool().unwrap_or(false)
}

/// Makes the worktree the call asks for, from the commit this conversation is on.
pub(super) async fn own_copy(ctx: &Context, input: &Value, parent: &Session) -> Result<Option<OwnCopy>, ToolError> {
    if !asks_own_copy(input) {
        return Ok(None);
    }
    if input["task_id"].as_str().is_some() {
        return Err(ToolError(
            "a continued subagent goes on where it worked before, so `worktree` cannot be given with `task_id`".into(),
        ));
    }
    let workspace = ctx
        .engine
        .store
        .workspace(&parent.workspace_id)?
        .ok_or_else(|| ToolError("this session's workspace is gone".into()))?;
    let name = crate::worktree::name_for(input["description"].as_str().unwrap_or_default());
    let created = ctx.engine.create_worktree(&workspace, &ctx.workspace, &name).await?;
    let mut said = format!(
        "It works in its own worktree `{name}`, on branch {} from {}.",
        created.branch, created.commit
    );
    if created.left_behind > 0 {
        let _ = write!(
            said,
            " {} uncommitted change(s) here are not in it.",
            created.left_behind
        );
    }
    let setup = Create::new(Bash::detect())
        .set_up(ctx, &workspace, &created.directory)
        .await?;
    said.push_str(&setup);

    Ok(Some(OwnCopy { name, said }))
}

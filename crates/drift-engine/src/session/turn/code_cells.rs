//! Runs `exec` and `wait`: a script runs on by itself, its calls the turn's own, each recorded as a part of its `exec`.

use super::calls::PreparedCall;
use super::*;
use crate::code_mode::{self, Drive, Ending, Status};
use crate::session::types::ToolImage;
use crate::tool::{Output, ToolError};
use futures_util::stream::FuturesUnordered;
use std::pin::Pin;
use std::time::Instant;

mod writes;

/// How long a stopped script has to report its end, so what it printed before the stop is kept.
const STOP_DRAIN: Duration = Duration::from_secs(1);

type Settled = (u32, Result<String, String>, Vec<ToolImage>);
type Nested<'a> = Pin<Box<dyn std::future::Future<Output = Settled> + Send + 'a>>;

/// How long one drive lets the script run before it hands back, and how much it hands back.
struct Budget {
    yield_after: Duration,
    max_tokens: usize,
}

impl Budget {
    fn new(yield_ms: u64, max_tokens: Option<usize>) -> Self {
        Self {
            yield_after: Duration::from_millis(yield_ms),
            max_tokens: max_tokens.unwrap_or(code_mode::DEFAULT_MAX_TOKENS),
        }
    }
}

impl Engine {
    /// Starts or resumes looking at a script and returns what it put out once it ends, yields or runs past its
    /// budget. The script and its calls run on by themselves meanwhile, so a yield never waits for them.
    pub(super) async fn drive_code(
        self: &Arc<Self>,
        scope: &CallScope<'_>,
        call: &PreparedCall,
        drive: &Drive,
    ) -> Result<Output, ToolError> {
        let started = Instant::now();
        let session = &scope.plan.session.id;
        let (id, script, budget) = match drive {
            Drive::Exec(reach) => {
                let input = call.input[crate::llm::FREEFORM_INPUT].as_str().unwrap_or_default();
                let source = code_mode::parse_source(input).map_err(ToolError)?;
                let stop = scope.abort.child_token();
                let (id, script) = self.code_cells.start(session, source.code, reach, stop);
                self.run_script(scope, &call.context.call_id, script.clone());
                let yield_ms = source.yield_time_ms.unwrap_or(code_mode::EXEC_YIELD_MS);
                (id, script, Budget::new(yield_ms, source.max_output_tokens))
            }
            Drive::Wait => {
                let id = crate::tool::required_str(&call.input, "cell_id")?;
                let script = self
                    .code_cells
                    .get(session, id)
                    .ok_or_else(|| ToolError(format!("No exec cell with ID {id} is running.")))?;
                if call.input["terminate"].as_bool() == Some(true) {
                    script.terminate();
                }
                let yield_ms = call.input["yield_time_ms"].as_f64().map(|ms| ms.max(0.0) as u64);
                let max_tokens = call.input["max_tokens"].as_f64().map(|tokens| tokens.max(0.0) as usize);
                (
                    id.to_string(),
                    script,
                    Budget::new(yield_ms.unwrap_or(code_mode::WAIT_YIELD_MS), max_tokens),
                )
            }
        };

        let out = observe(scope.abort, &call.context.progress, &script, budget.yield_after).await;
        let status = match out.ended {
            Some(ending) => ended(ending),
            None if script.stop.is_cancelled() => Status::Terminated,
            None => Status::Running(id.clone()),
        };
        if !matches!(status, Status::Running(_)) {
            self.code_cells.close(session, &id);
        }
        let mut texts = out.texts;
        texts.extend(self.script_checks(scope, &out.wrote).await);
        let text = code_mode::result(&status, started.elapsed(), &texts, budget.max_tokens);
        let metadata = ToolMetadata {
            state: Some(status.state().into()),
            images: (!out.images.is_empty()).then_some(out.images),
            ..ToolMetadata::default()
        };

        Ok(Output {
            title: status.header(),
            output: text,
            metadata,
        })
    }

    /// What the language servers and the project's checks say of the files the script's calls wrote: notes added to
    /// those calls after the script read their results, so they reach the model with the script's own.
    async fn script_checks(&self, scope: &CallScope<'_>, wrote: &[PartRow]) -> Vec<String> {
        if wrote.is_empty() || scope.abort.is_cancelled() {
            return Vec::new();
        }
        let mut step = StepWrites::default();
        for row in wrote {
            step.note(row);
        }
        let written: Vec<(String, usize)> = step
            .rows
            .iter()
            .map(|row| (call_id_of(row).to_string(), notes(row).len()))
            .collect();
        let checks = CallScope {
            plan: scope.plan,
            message: scope.message,
            files: scope.files,
            abort: scope.abort,
            wrote: Mutex::new(step),
            tree: Mutex::default(),
            early: Mutex::new(early::Early::new(scope.abort)),
        };
        self.report_diagnostics(&checks).await;
        self.check_step(&checks).await;

        let session = &scope.plan.session.id;
        written
            .into_iter()
            .filter_map(|(call_id, seen)| Some((self.store.call_part(session, &call_id).ok()??, seen)))
            .flat_map(|(row, seen)| notes(&row).into_iter().skip(seen))
            .collect()
    }

    /// Runs a script to its end as a task of its own, its calls the turn's own, recorded under the `exec` call that
    /// started it. They stop with the script: by `wait`'s `terminate`, at Stop or when the turn ends.
    fn run_script(self: &Arc<Self>, scope: &CallScope<'_>, parent: &str, script: Arc<code_mode::Script>) {
        let engine = self.clone();
        let plan = scope.plan.for_script();
        let message = scope.message.clone();
        let files = scope.files.clone();
        let parent = parent.to_string();
        tokio::spawn(async move {
            let calls = CallScope {
                plan: &plan,
                message: &message,
                files: &files,
                abort: &script.stop,
                wrote: Mutex::default(),
                tree: Mutex::default(),
                early: Mutex::new(early::Early::new(&script.stop)),
            };
            let ending = engine.pump(&calls, &parent, &script).await;
            script.update(|out| out.ended = Some(ending));
        });
    }

    /// Reads the script's events until it ends, starting each call it makes and settling it when it is done.
    async fn pump(self: &Arc<Self>, scope: &CallScope<'_>, parent: &str, script: &code_mode::Script) -> Ending {
        let mut events = script.cell.events.lock().await;
        let gate = writes::Gate::new();
        let mut running: FuturesUnordered<Nested<'_>> = FuturesUnordered::new();
        let mut made = 0;
        let ending = loop {
            tokio::select! {
                () = scope.abort.cancelled() => {
                    script.cell.terminate();
                    let drained = tokio::time::timeout(STOP_DRAIN, drain(&mut events, script));
                    let _ = futures_util::future::join(drained, settle_all(scope, script, &mut running)).await;
                    return Ending::Terminated;
                }
                Some(settled) = running.next() => settle(scope, script, settled),
                event = events.recv() => match event {
                    Some(code_mode::Event::Call { id: call_id, tool, input }) => {
                        made += 1;
                        let nested = NestedCall { number: made, call_id, tool, input };
                        running.push(self.nested(scope, parent, &gate, nested));
                    }
                    Some(code_mode::Event::Done(ending)) => break ending,
                    Some(event) => script.update(|out| out.take_event(event)),
                    None => break Ending::Failed("the script's runtime stopped".into()),
                },
            }
        };
        settle_all(scope, script, &mut running).await;

        ending
    }

    /// Runs one call a script made as the turn's own, recorded under the `exec` call that started the script, and
    /// settles the script's promise with its result: the text when it succeeded, a rejection with it when it did not.
    fn nested<'a>(
        self: &'a Arc<Self>,
        scope: &'a CallScope<'a>,
        parent: &'a str,
        gate: &'a writes::Gate,
        nested: NestedCall,
    ) -> Nested<'a> {
        Box::pin(async move {
            let NestedCall {
                number,
                call_id,
                tool,
                input,
            } = nested;
            let input = serde_json::from_str(&input).unwrap_or_else(|_| serde_json::Value::Object(Default::default()));
            let part = Part::ToolCall {
                call_id: format!("{parent}_{number}"),
                name: tool,
                input,
                status: ToolStatus::Pending,
                title: None,
                output: None,
                metadata: Some(Box::new(ToolMetadata {
                    cell: Some(parent.to_string()),
                    ..ToolMetadata::default()
                })),
                started_at: None,
                finished_at: None,
            };
            let mut row = match self.store.add_part(&scope.message.id, &scope.plan.session.id, part) {
                Ok(row) => row,
                Err(error) => {
                    return (
                        call_id,
                        Err(format!("the call could not be recorded ({error})")),
                        Vec::new(),
                    );
                }
            };
            self.hub.publish(Event::PartCreated { part: row.clone() });

            if let Ok(mut prepared) = self.prepare_call(scope, &mut row).await {
                let _lane = gate.lane().await;
                let kind = writes::Kind::of(&prepared);
                prepared.shared = kind == Some(writes::Kind::Shell);
                let entered = match kind {
                    Some(kind) => self.enter_write(scope, gate, kind, &mut row).await,
                    None => true,
                };
                if entered {
                    self.run_call(scope, &mut row, prepared).await;
                }
                if entered && kind.is_some() {
                    self.leave_write(scope, gate, &mut row).await;
                }
            }
            let (result, images) = settled(&row);

            (call_id, result, images)
        })
    }
}

/// Waits until the script ends or yields, its time runs out or the turn stops, and takes what it put out.
async fn observe(
    abort: &CancellationToken,
    progress: &crate::tool::Progress,
    script: &code_mode::Script,
    yield_after: Duration,
) -> code_mode::Out {
    script.update(|out| out.progress = progress.clone());
    let deadline = tokio::time::sleep(yield_after);
    tokio::pin!(deadline);
    loop {
        let changed = script.changed();
        if let Some(out) = script.take_ready() {
            return out;
        }
        tokio::select! {
            () = changed => {}
            () = &mut deadline => return script.take(),
            () = abort.cancelled() => {
                let _ = tokio::time::timeout(STOP_DRAIN * 2, script.ended()).await;
                return script.take();
            }
        }
    }
}

/// Gives a finished call's result to the script, and keeps its images and writes for whoever looks next.
fn settle(scope: &CallScope<'_>, script: &code_mode::Script, (call_id, result, images): Settled) {
    script.cell.settle(call_id, result);
    let wrote = std::mem::take(&mut *scope.wrote.lock().unwrap()).rows;
    script.update(|out| {
        out.images.extend(images);
        out.wrote.extend(wrote);
    });
}

async fn settle_all<'a>(scope: &CallScope<'_>, script: &code_mode::Script, running: &mut FuturesUnordered<Nested<'a>>) {
    while let Some(settled) = running.next().await {
        settle(scope, script, settled);
    }
}

/// One call a script asked for: its number in the script, the script's id for it, the tool and its JSON input.
struct NestedCall {
    number: usize,
    call_id: u32,
    tool: String,
    input: String,
}

/// What a stopped script put out before it ended.
async fn drain(events: &mut tokio::sync::mpsc::UnboundedReceiver<code_mode::Event>, script: &code_mode::Script) {
    while let Some(event) = events.recv().await {
        if matches!(event, code_mode::Event::Done(_)) {
            return;
        }
        script.update(|out| out.take_event(event));
    }
}

fn notes(row: &PartRow) -> Vec<String> {
    match &row.part {
        Part::ToolCall {
            metadata: Some(metadata),
            ..
        } => metadata.notes.clone().unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn ended(ending: Ending) -> Status {
    match ending {
        Ending::Completed => Status::Completed,
        Ending::Failed(error) => Status::Failed(error),
        Ending::Terminated => Status::Terminated,
    }
}

/// A finished nested call as its script sees it, with the images it kept for the script's own result.
fn settled(row: &PartRow) -> (Result<String, String>, Vec<ToolImage>) {
    let Part::ToolCall {
        status,
        output,
        metadata,
        ..
    } = &row.part
    else {
        return (Err("the call did not run".into()), Vec::new());
    };
    let text = output.clone().unwrap_or_default();
    let images = metadata
        .iter()
        .flat_map(|metadata| metadata.images.iter().flatten())
        .filter(|image| image.hash.is_some())
        .cloned()
        .collect();

    match status {
        ToolStatus::Done => (Ok(text), images),
        _ => (Err(text), images),
    }
}

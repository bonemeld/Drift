//! Runs `exec` and `wait`: a script's calls run as the turn's own, each recorded as a part of the call that drove it.

use super::calls::PreparedCall;
use super::*;
use crate::code_mode::{self, Cell, Drive, Ending, Status};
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

/// What a script put out during one drive.
#[derive(Default)]
struct Gathered {
    texts: Vec<String>,
    images: Vec<ToolImage>,
}

impl Gathered {
    fn take(&mut self, event: code_mode::Event, progress: &crate::tool::Progress) {
        match event {
            code_mode::Event::Text(text) => self.texts.push(text),
            code_mode::Event::Notify(text) => {
                self.texts.push(text);
                progress.show(ToolMetadata {
                    output: Some(self.texts.join("\n")),
                    ..ToolMetadata::default()
                });
            }
            code_mode::Event::Image { mime, data } => self.images.push(ToolImage {
                mime,
                data: Some(data),
                hash: None,
                extra: Default::default(),
            }),
            code_mode::Event::Call { .. } | code_mode::Event::Yield | code_mode::Event::Done(_) => {}
        }
    }
}

impl Engine {
    /// Starts or resumes a script and returns what it put out once it ends, yields or runs past its budget.
    pub(super) async fn drive_code(
        self: &Arc<Self>,
        scope: &CallScope<'_>,
        call: &PreparedCall,
        drive: &Drive,
    ) -> Result<Output, ToolError> {
        let started = Instant::now();
        let session = &scope.plan.session.id;
        let (id, cell, budget) = match drive {
            Drive::Exec(reach) => {
                let input = call.input[crate::llm::FREEFORM_INPUT].as_str().unwrap_or_default();
                let source = code_mode::parse_source(input).map_err(ToolError)?;
                let (id, cell) = self.code_cells.start(session, source.code, reach);
                let yield_ms = source.yield_time_ms.unwrap_or(code_mode::EXEC_YIELD_MS);
                (id, cell, Budget::new(yield_ms, source.max_output_tokens))
            }
            Drive::Wait => {
                let id = crate::tool::required_str(&call.input, "cell_id")?;
                let cell = self
                    .code_cells
                    .get(session, id)
                    .ok_or_else(|| ToolError(format!("No exec cell with ID {id} is running.")))?;
                if call.input["terminate"].as_bool() == Some(true) {
                    cell.terminate();
                }
                let yield_ms = call.input["yield_time_ms"].as_f64().map(|ms| ms.max(0.0) as u64);
                let max_tokens = call.input["max_tokens"].as_f64().map(|tokens| tokens.max(0.0) as usize);
                (
                    id.to_string(),
                    cell,
                    Budget::new(yield_ms.unwrap_or(code_mode::WAIT_YIELD_MS), max_tokens),
                )
            }
        };

        // The script's calls are a step of their own: their writes are checked when the drive is done.
        let calls = CallScope {
            plan: scope.plan,
            message: scope.message,
            files: scope.files,
            abort: scope.abort,
            wrote: Mutex::default(),
            tree: Mutex::default(),
            early: Mutex::new(early::Early::new(scope.abort)),
        };
        let (status, mut gathered) = self.pump(&calls, call, (&id, &cell), budget.yield_after).await;
        gathered.texts.extend(self.script_checks(&calls).await);
        if !matches!(status, Status::Running(_)) {
            self.code_cells.close(session, &id);
        }
        let text = code_mode::result(&status, started.elapsed(), &gathered.texts, budget.max_tokens);
        let metadata = ToolMetadata {
            state: Some(status.state().into()),
            images: (!gathered.images.is_empty()).then_some(gathered.images),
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
    async fn script_checks(&self, calls: &CallScope<'_>) -> Vec<String> {
        let written: Vec<(String, usize)> = calls
            .wrote
            .lock()
            .unwrap()
            .rows
            .iter()
            .map(|row| (call_id_of(row).to_string(), notes(row).len()))
            .collect();
        if written.is_empty() || calls.abort.is_cancelled() {
            return Vec::new();
        }
        self.report_diagnostics(calls).await;
        self.check_step(calls).await;

        let session = &calls.plan.session.id;
        written
            .into_iter()
            .filter_map(|(call_id, seen)| Some((self.store.call_part(session, &call_id).ok()??, seen)))
            .flat_map(|(row, seen)| notes(&row).into_iter().skip(seen))
            .collect()
    }

    /// Reads the script's events until it ends, yields or runs out its time, starting each call it makes. Calls
    /// already running finish before the drive returns; calls it makes after that wait for the next `wait`.
    async fn pump(
        self: &Arc<Self>,
        scope: &CallScope<'_>,
        call: &PreparedCall,
        (id, cell): (&str, &Cell),
        yield_after: Duration,
    ) -> (Status, Gathered) {
        let mut gathered = Gathered::default();
        let mut events = cell.events.lock().await;
        let gate = writes::Gate::new();
        let mut running: FuturesUnordered<Nested<'_>> = FuturesUnordered::new();
        let deadline = tokio::time::sleep(yield_after);
        tokio::pin!(deadline);

        let mut made = 0;
        let status = loop {
            tokio::select! {
                () = scope.abort.cancelled() => {
                    cell.terminate();
                    let ended = drain(&mut events, &mut gathered, &call.context.progress);
                    let _ = tokio::time::timeout(STOP_DRAIN, ended).await;
                    break Status::Terminated;
                }
                Some((call_id, result, images)) = running.next() => {
                    gathered.images.extend(images);
                    cell.settle(call_id, result);
                }
                event = events.recv() => match event {
                    Some(code_mode::Event::Call { id: call_id, tool, input }) => {
                        made += 1;
                        let nested = NestedCall { number: made, call_id, tool, input };
                        running.push(self.nested(scope, call, &gate, nested));
                    }
                    Some(code_mode::Event::Done(ending)) => break ended(ending),
                    Some(code_mode::Event::Yield) => break Status::Running(id.into()),
                    Some(event) => gathered.take(event, &call.context.progress),
                    None => break Status::Failed("the script's runtime stopped".into()),
                },
                () = &mut deadline => break Status::Running(id.into()),
            }
        };
        while let Some((call_id, result, images)) = running.next().await {
            gathered.images.extend(images);
            cell.settle(call_id, result);
        }

        (status, gathered)
    }

    /// Runs one call a script made as the turn's own, recorded under the call driving the script, and settles the
    /// script's promise with its result: the text when it succeeded, a rejection with it when it did not.
    fn nested<'a>(
        self: &'a Arc<Self>,
        scope: &'a CallScope<'a>,
        driver: &'a PreparedCall,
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
            let parent = &driver.context.call_id;
            let input = serde_json::from_str(&input).unwrap_or_else(|_| serde_json::Value::Object(Default::default()));
            let part = Part::ToolCall {
                call_id: format!("{parent}_{number}"),
                name: tool,
                input,
                status: ToolStatus::Pending,
                title: None,
                output: None,
                metadata: Some(Box::new(ToolMetadata {
                    cell: Some(parent.clone()),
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

/// One call a script asked for: its number in this drive, the script's id for it, the tool and its JSON input.
struct NestedCall {
    number: usize,
    call_id: u32,
    tool: String,
    input: String,
}

/// What a stopped script put out before it ended.
async fn drain(
    events: &mut tokio::sync::mpsc::UnboundedReceiver<code_mode::Event>,
    gathered: &mut Gathered,
    progress: &crate::tool::Progress,
) {
    while let Some(event) = events.recv().await {
        if matches!(event, code_mode::Event::Done(_)) {
            return;
        }
        gathered.take(event, progress);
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

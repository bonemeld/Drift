//! How a script's calls share the workspace: all run at once, up to [`LANES`]. Shell writes run together under one
//! capture of the tree and named-file writes together under their own captures, but the two kinds never overlap, so
//! no change is counted twice in undo.

use super::super::calls::PreparedCall;
use super::super::*;

/// Calls a script may have running at once.
const LANES: usize = 64;

/// How a call writes: through the shell, which may change anything, or to the files it names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Shell,
    Named,
}

impl Kind {
    /// `None` for a call that reads, or writes nothing in the workspace (a browser action), which never waits.
    pub(super) fn of(call: &PreparedCall) -> Option<Self> {
        if !call.tool.call_mutates(&call.input) {
            return None;
        }

        match call.tool.touches(&call.context, &call.input) {
            None => Some(Self::Shell),
            Some(files) if files.is_empty() => None,
            Some(_) => Some(Self::Named),
        }
    }
}

pub(super) struct Gate {
    lanes: tokio::sync::Semaphore,
    state: tokio::sync::Mutex<State>,
    changed: tokio::sync::Notify,
}

/// The kind of write running now, how many, and the tree a shell group began on.
#[derive(Default)]
struct State {
    kind: Option<Kind>,
    running: usize,
    capture: Option<changes::Capture>,
}

impl Gate {
    pub(super) fn new() -> Self {
        Self {
            lanes: tokio::sync::Semaphore::new(LANES),
            state: tokio::sync::Mutex::default(),
            changed: tokio::sync::Notify::new(),
        }
    }

    pub(super) async fn lane(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        self.lanes.acquire().await.ok()
    }
}

impl Engine {
    /// Waits until writes of `kind` may run. The first shell write of a group captures the tree for all of it; false
    /// when that capture failed, which settled `row`.
    pub(super) async fn enter_write(&self, scope: &CallScope<'_>, gate: &Gate, kind: Kind, row: &mut PartRow) -> bool {
        loop {
            let changed = gate.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();

            let mut state = gate.state.lock().await;
            if state.kind.is_none_or(|running| running == kind) {
                if kind == Kind::Shell && state.running == 0 {
                    match self.before_write(scope, row, Some(None)).await {
                        Ok(capture) => state.capture = capture,
                        Err(_) => return false,
                    }
                }
                state.kind = Some(kind);
                state.running += 1;
                return true;
            }
            drop(state);
            changed.await;
        }
    }

    /// Ends a write. The last of a shell group records what the whole group changed on `row`, its last call.
    pub(super) async fn leave_write(&self, scope: &CallScope<'_>, gate: &Gate, row: &mut PartRow) {
        let mut state = gate.state.lock().await;
        state.running -= 1;
        if state.running > 0 {
            return;
        }
        state.kind = None;
        if let Some(capture) = state.capture.take() {
            let (_, _, history) = self.history_of(scope, capture, ToolStatus::Done, String::new()).await;
            self.attach_history(scope, row, history);
        }
        drop(state);
        gate.changed.notify_waiters();
    }

    fn attach_history(&self, scope: &CallScope<'_>, row: &mut PartRow, history: Option<ToolMetadata>) {
        let Part::ToolCall { output, metadata, .. } = &mut row.part else {
            return;
        };
        let mut merged = metadata.take().map(|metadata| *metadata).unwrap_or_default();
        let mut text = output.take().unwrap_or_default();
        if let Some(note) = history.as_ref().and_then(|history| history.history_error.clone()) {
            crate::tool::add_note(&mut text, &mut merged, &note);
        }
        *output = Some(text);
        *metadata = merged.merged(history).map(Box::new);

        if self.store.save_part(row).is_ok() {
            self.hub.publish(Event::PartUpdated { part: row.clone() });
        }
        scope.wrote.lock().unwrap().note(row);
    }
}

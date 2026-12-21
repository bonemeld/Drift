//! Running scripts: each runs on by itself, its calls included, while `exec` and `wait` only look at what it put out.

use super::{Cell, Ending, Event, Reach};
use crate::session::types::{PartRow, ToolImage, ToolMetadata};
use crate::tool::Progress;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

/// Running scripts a session keeps; starting one more stops the oldest.
pub(super) const MAX_CELLS: usize = 16;

/// A running `exec` script: its cell, what it put out since a caller last looked, and the token that stops it and every
/// call it made.
pub(crate) struct Script {
    pub(crate) cell: Cell,
    pub(crate) stop: CancellationToken,
    out: Mutex<Out>,
    changed: tokio::sync::Notify,
}

/// What a script put out since `exec` or `wait` last took it.
#[derive(Default)]
pub(crate) struct Out {
    pub(crate) texts: Vec<String>,
    pub(crate) images: Vec<ToolImage>,
    /// The writing calls it made, for the checks run when its output is taken.
    pub(crate) wrote: Vec<PartRow>,
    /// It called `yield_control()`.
    pub(crate) yielded: bool,
    pub(crate) ended: Option<Ending>,
    /// The call looking at it now, which shows `notify` at once.
    pub(crate) progress: Progress,
}

impl Out {
    pub(crate) fn take_event(&mut self, event: Event) {
        match event {
            Event::Text(text) => self.texts.push(text),
            Event::Notify(text) => {
                self.texts.push(text);
                self.progress.show(ToolMetadata {
                    output: Some(self.texts.join("\n")),
                    ..ToolMetadata::default()
                });
            }
            Event::Image { mime, data } => self.images.push(ToolImage {
                mime,
                data: Some(data),
                hash: None,
                extra: Default::default(),
            }),
            Event::Yield => self.yielded = true,
            Event::Call { .. } | Event::Done(_) => {}
        }
    }
}

impl Script {
    /// Stops the script and every call it made that is still running.
    pub(crate) fn terminate(&self) {
        self.stop.cancel();
        self.cell.terminate();
    }

    pub(crate) fn update<T>(&self, change: impl FnOnce(&mut Out) -> T) -> T {
        let changed = change(&mut self.out.lock().unwrap());
        self.changed.notify_waiters();

        changed
    }

    /// Takes what the script put out when it has ended or yielded, `None` while it runs on.
    pub(crate) fn take_ready(&self) -> Option<Out> {
        let mut out = self.out.lock().unwrap();
        (out.ended.is_some() || out.yielded).then(|| std::mem::take(&mut *out))
    }

    /// Takes what the script put out so far, whatever state it is in.
    pub(crate) fn take(&self) -> Out {
        std::mem::take(&mut *self.out.lock().unwrap())
    }

    /// Resolves once the script has ended.
    pub(crate) async fn ended(&self) {
        loop {
            let changed = self.changed();
            let ended = self.out.lock().unwrap().ended.is_some();
            if ended {
                return;
            }
            changed.await;
        }
    }

    /// Resolves at the next change, for a waiter that checks the script first and does not miss one made meanwhile.
    pub(crate) fn changed(&self) -> std::pin::Pin<Box<tokio::sync::futures::Notified<'_>>> {
        let mut notified = Box::pin(self.changed.notified());
        notified.as_mut().enable();

        notified
    }
}

/// Each session's running scripts and the values they `store`.
#[derive(Default)]
pub(crate) struct Cells {
    sessions: Mutex<HashMap<String, SessionCells>>,
}

#[derive(Default)]
struct SessionCells {
    next: u64,
    running: VecDeque<(String, Arc<Script>)>,
    stored: Arc<Mutex<HashMap<String, String>>>,
}

impl Cells {
    /// Starts a script running `code`, stopped by `stop`, stopping the session's oldest when it already has
    /// [`MAX_CELLS`].
    pub(crate) fn start(
        &self,
        session: &str,
        code: String,
        reach: &[Reach],
        stop: CancellationToken,
    ) -> (String, Arc<Script>) {
        let mut sessions = self.sessions.lock().unwrap();
        let cells = sessions.entry(session.into()).or_default();
        cells.next += 1;
        let id = cells.next.to_string();
        if cells.running.len() >= MAX_CELLS
            && let Some((_, oldest)) = cells.running.pop_front()
        {
            oldest.terminate();
        }
        let script = Arc::new(Script {
            cell: Cell::start(code, reach, cells.stored.clone()),
            stop,
            out: Mutex::default(),
            changed: tokio::sync::Notify::new(),
        });
        cells.running.push_back((id.clone(), script.clone()));

        (id, script)
    }

    pub(crate) fn get(&self, session: &str, id: &str) -> Option<Arc<Script>> {
        let sessions = self.sessions.lock().unwrap();
        let cells = sessions.get(session)?;

        cells
            .running
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, script)| script.clone())
    }

    /// Forgets a script that ended and whose end was taken.
    pub(crate) fn close(&self, session: &str, id: &str) {
        if let Some(cells) = self.sessions.lock().unwrap().get_mut(session) {
            cells.running.retain(|(known, _)| known != id);
        }
    }

    /// Stops every script the session still runs, with their calls, at the end of its turn; what they stored stays.
    pub(crate) fn stop_all(&self, session: &str) {
        let Some(running) = self
            .sessions
            .lock()
            .unwrap()
            .get_mut(session)
            .map(|cells| std::mem::take(&mut cells.running))
        else {
            return;
        };
        for (_, script) in running {
            script.terminate();
        }
    }
}

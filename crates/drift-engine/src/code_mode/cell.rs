//! One `exec` cell: the model's module running in QuickJS on a thread of its own, talking to its driver by channels.

use rquickjs::{Context, Ctx, Function, Module, Object, Promise, Runtime, Value, promise::PromiseState};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

const PRELUDE: &str = include_str!("prelude.js");
/// The most memory one cell's heap may take; past it, allocation fails and the script with it.
const MEMORY: usize = 1 << 30;
const THREAD_STACK: usize = 16 << 20;
/// Below the thread's own stack, so deep recursion is a catchable `RangeError`, never a crash.
const JS_STACK: usize = 8 << 20;

/// What a running cell tells its driver.
#[derive(Debug, PartialEq)]
pub(crate) enum Event {
    Text(String),
    Image {
        mime: String,
        data: String,
    },
    /// Text the user should see at once; it joins the output too.
    Notify(String),
    Call {
        id: u32,
        tool: String,
        input: String,
    },
    Yield,
    /// The module settled, or the cell was stopped: [`Ending`].
    Done(Ending),
}

#[derive(Debug, PartialEq)]
pub(crate) enum Ending {
    Completed,
    Failed(String),
    Terminated,
}

enum Reply {
    Settle { id: u32, result: Result<String, String> },
    Stop,
}

/// A nested tool as the script reaches it: `tools[name]`, calling `tool`, taking a bare string as `bare`.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Reach {
    pub name: String,
    pub tool: String,
    pub description: String,
    pub bare: Option<String>,
}

/// Stops a cell: `stop` ends it as terminated, `exit` as completed. Either interrupts a script that never yields.
#[derive(Default)]
struct Flags {
    stop: AtomicBool,
    exit: AtomicBool,
}

impl Flags {
    fn interrupted(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.exit.load(Ordering::Relaxed)
    }
}

/// The driver's side of a running cell. Dropping it stops the script.
pub(crate) struct Cell {
    replies: mpsc::Sender<Reply>,
    pub(crate) events: tokio::sync::Mutex<UnboundedReceiver<Event>>,
    flags: Arc<Flags>,
}

impl Cell {
    /// Starts `source` as a module with `tools` reachable; `stored` is the session's map behind `store` and `load`.
    pub(crate) fn start(source: String, tools: &[Reach], stored: Arc<Mutex<HashMap<String, String>>>) -> Self {
        let (replies, inbox) = mpsc::channel();
        let (events, outbox) = unbounded_channel();
        let flags = Arc::new(Flags::default());
        let catalog = serde_json::to_string(tools).unwrap_or_else(|_| "[]".into());
        let host = Host {
            events: events.clone(),
            inbox,
            flags: flags.clone(),
            stored,
        };

        let spawned = std::thread::Builder::new()
            .name("drift-exec".into())
            .stack_size(THREAD_STACK)
            .spawn(move || {
                let ending = host.run(&source, &catalog);
                let _ = host.events.send(Event::Done(ending));
            });
        if let Err(error) = spawned {
            let _ = events.send(Event::Done(Ending::Failed(format!(
                "the script could not start: {error}"
            ))));
        }

        Self {
            replies,
            events: tokio::sync::Mutex::new(outbox),
            flags,
        }
    }

    pub(crate) fn settle(&self, id: u32, result: Result<String, String>) {
        let _ = self.replies.send(Reply::Settle { id, result });
    }

    pub(crate) fn terminate(&self) {
        self.flags.stop.store(true, Ordering::Relaxed);
        let _ = self.replies.send(Reply::Stop);
    }
}

impl Drop for Cell {
    fn drop(&mut self) {
        self.terminate();
    }
}

/// The cell thread's side: everything the script's host functions reach.
struct Host {
    events: UnboundedSender<Event>,
    inbox: mpsc::Receiver<Reply>,
    flags: Arc<Flags>,
    stored: Arc<Mutex<HashMap<String, String>>>,
}

/// Timers and call ids, shared by the host functions on the cell's own thread.
#[derive(Default)]
struct Clock {
    next_call: u32,
    next_timer: u32,
    timers: BTreeMap<u32, Instant>,
}

impl Clock {
    fn next_due(&self) -> Option<(u32, Instant)> {
        self.timers
            .iter()
            .map(|(id, due)| (*id, *due))
            .min_by_key(|(id, due)| (*due, *id))
    }
}

/// The prelude's hooks the loop calls back into.
struct Hooks<'js> {
    settle: Function<'js>,
    fire: Function<'js>,
    describe: Function<'js>,
}

impl Host {
    fn run(&self, source: &str, catalog: &str) -> Ending {
        let Ok(runtime) = Runtime::new() else {
            return Ending::Failed("the JavaScript runtime could not start".into());
        };
        runtime.set_memory_limit(MEMORY);
        runtime.set_max_stack_size(JS_STACK);
        let flags = self.flags.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || flags.interrupted())));
        let Ok(context) = Context::full(&runtime) else {
            return Ending::Failed("the JavaScript context could not start".into());
        };

        context.with(|ctx| self.evaluate(&ctx, source, catalog))
    }

    fn evaluate<'js>(&self, ctx: &Ctx<'js>, source: &str, catalog: &str) -> Ending {
        let clock = Rc::new(RefCell::new(Clock::default()));
        let hooks = match self.install(ctx, catalog, &clock) {
            Ok(hooks) => hooks,
            Err(error) => return Ending::Failed(format!("the script's globals could not be set up: {error}")),
        };
        match Module::evaluate(ctx.clone(), "exec", source) {
            Ok(main) => self.pump(ctx, &hooks, &main, &clock),
            Err(error) => self.ending(Some(failure(ctx, &hooks, error))),
        }
    }

    /// Runs jobs, settles calls and fires timers until the module settles or the cell is stopped.
    fn pump<'js>(&self, ctx: &Ctx<'js>, hooks: &Hooks<'js>, main: &Promise<'js>, clock: &Rc<RefCell<Clock>>) -> Ending {
        loop {
            while ctx.drain_jobs().is_err() && !self.flags.interrupted() {}
            match main.state() {
                _ if self.flags.interrupted() => return self.ending(None),
                PromiseState::Resolved => return Ending::Completed,
                PromiseState::Rejected => {
                    let reason = match main.result::<Value>() {
                        Some(Err(rquickjs::Error::Exception)) | None => ctx.catch(),
                        Some(Err(error)) => return Ending::Failed(error.to_string()),
                        Some(Ok(value)) => value,
                    };
                    return self.ending(Some(describe(hooks, reason)));
                }
                PromiseState::Pending => {}
            }

            let due = clock.borrow().next_due();
            let reply = match due {
                Some((_, at)) => self.inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => self.inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let outcome = match reply {
                Ok(Reply::Settle { id, result }) => {
                    let (ok, text) = match result {
                        Ok(text) => (true, text),
                        Err(text) => (false, text),
                    };
                    hooks.settle.call::<_, ()>((id, ok, text))
                }
                Ok(Reply::Stop) | Err(RecvTimeoutError::Disconnected) => return Ending::Terminated,
                Err(RecvTimeoutError::Timeout) => {
                    let id = due.map(|(id, _)| id).unwrap_or_default();
                    clock.borrow_mut().timers.remove(&id);
                    hooks.fire.call::<_, ()>((id,))
                }
            };
            if let Err(error) = outcome {
                return self.ending(Some(failure(ctx, hooks, error)));
            }
        }
    }

    /// How the script ended once it stopped running: a stop or `exit()` outranks whatever it threw.
    fn ending(&self, error: Option<String>) -> Ending {
        if self.flags.stop.load(Ordering::Relaxed) {
            Ending::Terminated
        } else if self.flags.exit.load(Ordering::Relaxed) {
            Ending::Completed
        } else {
            error.map_or(Ending::Completed, Ending::Failed)
        }
    }

    fn install<'js>(&self, ctx: &Ctx<'js>, catalog: &str, clock: &Rc<RefCell<Clock>>) -> rquickjs::Result<Hooks<'js>> {
        let host = Object::new(ctx.clone())?;
        self.install_output(ctx, &host)?;
        self.install_calls(ctx, &host, clock)?;
        self.install_store(ctx, &host)?;

        let prelude: Function = ctx.eval(PRELUDE)?;
        let catalog = ctx.json_parse(catalog)?;
        let hooks: Object = prelude.call((host, catalog))?;

        Ok(Hooks {
            settle: hooks.get("settle")?,
            fire: hooks.get("fire")?,
            describe: hooks.get("describe")?,
        })
    }

    fn install_output<'js>(&self, ctx: &Ctx<'js>, host: &Object<'js>) -> rquickjs::Result<()> {
        let events = self.events.clone();
        host.set(
            "text",
            Function::new(ctx.clone(), move |text: String| send(&events, Event::Text(text)))?,
        )?;
        let events = self.events.clone();
        host.set(
            "notify",
            Function::new(ctx.clone(), move |text: String| send(&events, Event::Notify(text)))?,
        )?;
        let events = self.events.clone();
        let image = move |mime: String, data: String| send(&events, Event::Image { mime, data });
        host.set("image", Function::new(ctx.clone(), image)?)?;
        let events = self.events.clone();
        host.set(
            "yield",
            Function::new(ctx.clone(), move || send(&events, Event::Yield))?,
        )?;
        let flags = self.flags.clone();
        host.set(
            "exit",
            Function::new(ctx.clone(), move || flags.exit.store(true, Ordering::Relaxed))?,
        )
    }

    fn install_calls<'js>(
        &self,
        ctx: &Ctx<'js>,
        host: &Object<'js>,
        clock: &Rc<RefCell<Clock>>,
    ) -> rquickjs::Result<()> {
        let (events, calls) = (self.events.clone(), clock.clone());
        let call = move |tool: String, input: String| {
            let mut clock = calls.borrow_mut();
            clock.next_call += 1;
            send(
                &events,
                Event::Call {
                    id: clock.next_call,
                    tool,
                    input,
                },
            );
            clock.next_call
        };
        host.set("call", Function::new(ctx.clone(), call)?)?;

        let timers = clock.clone();
        let timer = move |delay: f64| {
            let mut clock = timers.borrow_mut();
            clock.next_timer += 1;
            let id = clock.next_timer;
            let wait = Duration::try_from_secs_f64(delay / 1000.0).unwrap_or(Duration::MAX);
            clock
                .timers
                .insert(id, Instant::now().checked_add(wait).unwrap_or_else(far_future));
            id
        };
        host.set("timer", Function::new(ctx.clone(), timer)?)?;
        let timers = clock.clone();
        let clear = move |id: u32| {
            timers.borrow_mut().timers.remove(&id);
        };
        host.set("clear", Function::new(ctx.clone(), clear)?)
    }

    fn install_store<'js>(&self, ctx: &Ctx<'js>, host: &Object<'js>) -> rquickjs::Result<()> {
        let stored = self.stored.clone();
        let store = move |key: String, json: String| {
            stored.lock().unwrap().insert(key, json);
        };
        host.set("store", Function::new(ctx.clone(), store)?)?;
        let stored = self.stored.clone();
        host.set(
            "load",
            Function::new(ctx.clone(), move |key: String| {
                stored.lock().unwrap().get(&key).cloned()
            })?,
        )
    }
}

fn send(events: &UnboundedSender<Event>, event: Event) {
    let _ = events.send(event);
}

/// A day on, for a timer too far off to name: the script settles or is stopped long before.
fn far_future() -> Instant {
    Instant::now() + Duration::from_secs(86_400)
}

/// What the script threw, as text, when a call into it failed.
fn failure<'js>(ctx: &Ctx<'js>, hooks: &Hooks<'js>, error: rquickjs::Error) -> String {
    match error {
        rquickjs::Error::Exception => describe(hooks, ctx.catch()),
        error => error.to_string(),
    }
}

fn describe<'js>(hooks: &Hooks<'js>, value: Value<'js>) -> String {
    hooks
        .describe
        .call::<_, String>((value,))
        .unwrap_or_else(|_| "the script threw a value that cannot be shown".into())
}

#[cfg(test)]
mod tests;

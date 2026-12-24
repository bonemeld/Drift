//! The computers this one is linked with, and the way to the engine of each.

use std::borrow::Cow;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use drift_remote_client::computers::Computers;
use drift_remote_client::line::Line;
use drift_remote_client::proxy::{Proxy, Shared};
use drift_types::remote::{Computer, Listed, Nearby, Waiting};

use super::Remote;
use super::far::Far;
use crate::engine::{Client, Pending};

struct Linked {
    /// Knows the computers and links them; its server is for a WebView, and is never started.
    proxy: Proxy,
    remote: Remote,
    lines: Mutex<HashMap<String, Arc<Line>>>,
}

static LINKED: OnceLock<Linked> = OnceLock::new();

/// This computer, as the others know it.
struct Desktop(Remote);

impl drift_remote_client::Host for Desktop {
    fn asset(&self, _: &str) -> Option<Cow<'static, [u8]>> {
        None
    }

    fn device_name(&self) -> String {
        drift_remote::computer_name()
    }

    fn broadcasts(&self) -> Vec<Ipv4Addr> {
        drift_remote::broadcasts()
    }

    fn this_computer_id(&self) -> Option<String> {
        self.0.id()
    }
}

pub(super) fn start(data_dir: &Path, remote: &Remote) {
    let computers = Computers::load(data_dir.join("computers.json"), None);
    let desktop = Arc::new(Desktop(remote.clone()));
    let page = data_dir.join("computer-ui-storage.json");
    LINKED.get_or_init(|| Linked {
        proxy: Shared::new(computers, desktop, String::new(), 0, page),
        remote: remote.clone(),
        lines: Mutex::default(),
    });
}

fn linked() -> &'static Linked {
    LINKED.get().expect("the computers are read before the window opens")
}

fn line(id: &str) -> Arc<Line> {
    let linked = linked();
    let mut lines = linked.lines.lock().expect("the lines are whole");
    lines
        .entry(id.to_string())
        .or_insert_with(|| Line::new(linked.proxy.clone(), id.to_string()))
        .clone()
}

/// The engine of the computer `id`.
pub(super) fn client(id: &str) -> Client {
    Client::new(Far {
        line: line(id),
        runtime: linked().remote.runtime(),
    })
}

/// The linked computers, and whether each shows as a tab.
pub fn known() -> (Vec<Computer>, bool) {
    let computers = linked().proxy.computers.lock().expect("the computers are whole");
    let list = computers.list().iter().map(|computer| Computer {
        id: computer.id.clone(),
        name: computer.name.clone(),
        address: computer.addresses.first().map(ToString::to_string),
        anywhere: computer.tunnel.is_some(),
        active: false,
    });
    (list.collect(), computers.tabs())
}

pub fn set_tabs(on: bool) -> Result<(), String> {
    let mut computers = linked().proxy.computers.lock().expect("the computers are whole");
    computers.set_tabs(on).map_err(|error| error.to_string())
}

/// The computers that answer now, by id.
pub fn online() -> Pending<Result<Vec<String>, String>> {
    linked().remote.spawn(async { Ok(linked().proxy.online().await) })
}

pub fn list() -> Pending<Result<Listed, String>> {
    let (computers, tabs) = known();
    let local = Some(drift_remote::computer_name());
    Box::pin(async move { Ok(Listed { computers, local, tabs }) })
}

pub fn nearby() -> Pending<Result<Vec<Nearby>, String>> {
    linked().remote.spawn(async { linked().proxy.nearby().await })
}

pub fn ask(address: String) -> Pending<Result<Waiting, String>> {
    linked().remote.spawn(async move { linked().proxy.ask(&address).await })
}

/// Waits for the computer's user, giving the id it is linked by.
pub fn answer(id: String) -> Pending<Result<String, String>> {
    linked()
        .remote
        .spawn(async move { linked().proxy.answer(&id).await.map(|(id, _)| id) })
}

pub fn cancel(id: String) -> Pending<Result<(), String>> {
    linked().remote.spawn(async move {
        linked().proxy.cancel(&id).await;
        Ok(())
    })
}

/// Reaches a computer, which the window can show once it is.
pub fn choose(id: String) -> Pending<Result<(), String>> {
    linked().remote.spawn(async move {
        let reached = line(&id).open().await;
        reached.map(|_| ()).map_err(|error| error.to_string())
    })
}

pub fn forget(id: String) -> Pending<Result<(), String>> {
    linked().remote.spawn(async move {
        linked().lines.lock().expect("the lines are whole").remove(&id);
        linked().proxy.forget(&id);
        Ok(())
    })
}

//! What the computers page asks of the app: the linked PCs, the computers nearby, asking one to connect and waiting
//! for its answer, choosing or forgetting one, and going back to this device's own Drift where it has one.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use drift_types::remote::{Computer, Device, Listed, Look, Watch};
use serde::Deserialize;
use serde_json::json;

use super::Proxy;
use crate::Host;

/// What the system shows of an app that stays awake.
const WATCHING: &str = "drift.phone.watching";

pub(super) fn routes() -> Router<Proxy> {
    Router::new()
        .route("/computers", get(computers))
        .route("/nearby", get(nearby))
        .route("/online", get(online))
        .route("/tabs", post(set_tabs))
        .route("/ask", post(ask))
        .route("/answer", post(answer))
        .route("/cancel", post(cancel))
        .route("/use", post(use_computer))
        .route("/forget", post(forget))
        .route("/local", post(local))
        .route("/window", post(window))
        .route("/device", get(device))
        .route("/watch", post(set_watch))
        .route("/lock", post(set_lock))
        .route("/look", post(dress))
        .route("/clipboard", get(clipboard))
        .route("/handed", get(handed))
}

#[derive(Deserialize)]
struct Address {
    address: String,
}

#[derive(Deserialize)]
struct Switch {
    on: bool,
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

async fn computers(State(proxy): State<Proxy>) -> Response {
    let computers = proxy.computers.lock().unwrap();
    let active = computers.active().map(|computer| computer.id.clone());
    let list = computers
        .list()
        .iter()
        .map(|computer| Computer {
            id: computer.id.clone(),
            name: computer.name.clone(),
            address: computer.addresses.first().map(ToString::to_string),
            anywhere: computer.tunnel.is_some(),
            active: active.as_deref() == Some(computer.id.as_str()),
        })
        .collect();

    Json(Listed {
        computers: list,
        local: proxy.host.this_computer(),
        tabs: computers.tabs(),
    })
    .into_response()
}

async fn nearby(State(proxy): State<Proxy>) -> Response {
    match proxy.nearby().await {
        Ok(found) => Json(json!({ "nearby": found })).into_response(),
        Err(error) => refuse(&error),
    }
}

async fn online(State(proxy): State<Proxy>) -> Response {
    Json(json!({ "online": proxy.online().await })).into_response()
}

/// Shows each computer as a tab at the top of a desktop's sidebar, or stops.
async fn set_tabs(State(proxy): State<Proxy>, Json(body): Json<Switch>) -> Response {
    match proxy.computers.lock().unwrap().set_tabs(body.on) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => refuse(&error.to_string()),
    }
}

async fn ask(State(proxy): State<Proxy>, Json(body): Json<Address>) -> Response {
    match proxy.ask(&body.address).await {
        Ok(waiting) => Json(waiting).into_response(),
        Err(error) => refuse(&error),
    }
}

async fn answer(State(proxy): State<Proxy>, Json(body): Json<Id>) -> Response {
    match proxy.answer(&body.id).await {
        Ok((id, name)) => Json(json!({ "id": id, "linked": name })).into_response(),
        Err(error) => refuse(&error),
    }
}

async fn cancel(State(proxy): State<Proxy>, Json(body): Json<Id>) -> Response {
    proxy.cancel(&body.id).await;
    Json(json!({ "ok": true })).into_response()
}

async fn use_computer(State(proxy): State<Proxy>, Json(body): Json<Id>) -> Response {
    let computer = proxy.computers.lock().unwrap().get(&body.id).cloned();
    let Some(computer) = computer else {
        return refuse("that computer is not linked");
    };

    match proxy.connect(&computer).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => refuse(&error.to_string()),
    }
}

/// Removes a PC from this device, signing the device out of it when it can be reached.
async fn forget(State(proxy): State<Proxy>, Json(body): Json<Id>) -> Response {
    proxy.forget(&body.id);
    Json(json!({ "ok": true })).into_response()
}

async fn local(State(proxy): State<Proxy>) -> Response {
    match proxy.leave() {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => refuse(&error),
    }
}

/// Moves a PC to a window of its own; the window that asked shows this device's own Drift again.
async fn window(State(proxy): State<Proxy>, Json(body): Json<Id>) -> Response {
    let computer = proxy.computers.lock().unwrap().get(&body.id).cloned();
    let Some(computer) = computer else {
        return refuse("that computer is not linked");
    };

    match proxy.open_in_window(&computer).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => refuse(&error),
    }
}

async fn device(State(proxy): State<Proxy>) -> Response {
    let locks = tokio::task::spawn_blocking({
        let proxy = proxy.clone();
        move || proxy.host.locks()
    });
    let watches = proxy.watching().on;
    Json(Device {
        watches,
        locks: locks.await.unwrap_or_default(),
    })
    .into_response()
}

/// The app stays awake out of sight only while there is something to watch for, and only with its user's leave.
async fn set_watch(State(proxy): State<Proxy>, Json(mut settings): Json<Watch>) -> Response {
    let computer = proxy
        .computers
        .lock()
        .unwrap()
        .active()
        .map(|computer| computer.name.clone());
    let label = settings.words.get(WATCHING).cloned().unwrap_or_default();
    let label = label.replace("{{computer}}", &computer.unwrap_or_default());
    let (host, on) = (proxy.host.clone(), settings.on);
    let stays = tokio::task::spawn_blocking(move || host.stay(on.then_some(label.as_str()))).await;
    settings.on = stays.unwrap_or_default();
    match proxy.set_watch(settings) {
        Ok(()) => device(State(proxy)).await,
        Err(error) => refuse(&error.to_string()),
    }
}

async fn set_lock(State(proxy): State<Proxy>, Json(body): Json<Switch>) -> Response {
    act(proxy, move |host| host.set_lock(body.on)).await
}

async fn dress(State(proxy): State<Proxy>, Json(look): Json<Look>) -> Response {
    act(proxy, move |host| host.dress(&look)).await
}

async fn clipboard(State(proxy): State<Proxy>) -> Response {
    let text = tokio::task::spawn_blocking(move || proxy.host.clipboard()).await;
    Json(json!({ "text": text.unwrap_or_default() })).into_response()
}

/// Has the app do something of its own, off the threads that answer.
async fn act(proxy: Proxy, act: impl FnOnce(&dyn Host) + Send + 'static) -> Response {
    match tokio::task::spawn_blocking(move || act(&*proxy.host)).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => refuse(&error.to_string()),
    }
}

/// Answers once something is given to the app from outside, so the page asks again after each answer.
async fn handed(State(proxy): State<Proxy>) -> Response {
    Json(proxy.taken().await).into_response()
}

fn refuse(message: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": message }))).into_response()
}

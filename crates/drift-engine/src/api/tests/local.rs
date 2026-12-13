use axum::http::{Method, StatusCode};

use super::*;
use crate::api::{Control, Frame, Incoming, Local};

fn engine() -> (Arc<Engine>, TempDir) {
    let directory = crate::platform::temp::test_run().join(format!("drift-local-{}", crate::random_hex(8)));
    let options = crate::Options {
        file_credentials: true,
        ..Default::default()
    };

    (Engine::open_with(&directory, options).unwrap(), TempDir(directory))
}

#[tokio::test]
async fn a_client_in_process_is_answered_by_the_same_routes_with_no_listener() {
    let (engine, directory) = engine();
    let local = Local::new(engine);

    let health = local.request(Method::GET, "/health", None).await.unwrap();
    assert_eq!(health.status, StatusCode::OK);

    let body = json!({ "path": directory.0.to_string_lossy(), "name": "ws" });
    let body = body.to_string().into_bytes();
    let created = local.request(Method::POST, "/workspaces", Some(body)).await.unwrap();
    assert!(created.status.is_success(), "{created:?}");
    let listed = local.request(Method::GET, "/workspaces", None).await.unwrap();
    let listed: Vec<Workspace> = serde_json::from_slice(&listed.body).unwrap();
    assert_eq!(listed.len(), 1);

    let missing = local.request(Method::GET, "/sessions/none", None).await.unwrap();
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_socket_in_process_says_hello_then_hands_events_over_as_values_and_takes_replies() {
    let (engine, directory) = engine();
    let local = Local::new(engine.clone());
    let mut socket = local.events(None);

    let Some(Frame::Control(Control::Hello { seq, instance, .. })) = socket.frames.recv().await else {
        panic!("the first frame is the hello");
    };
    assert_eq!((seq, instance), (0, engine.hub.instance.clone()));

    let workspace = engine
        .store
        .add_workspace(&directory.0.to_string_lossy(), "ws", "")
        .unwrap();
    engine.hub.publish(Event::WorkspaceCreated {
        workspace: workspace.clone(),
    });
    let Some(Frame::Event(envelope)) = socket.frames.recv().await else {
        panic!("an event follows");
    };
    assert_eq!(envelope.event, Event::WorkspaceCreated { workspace });

    let open = Incoming::WorkspaceOpen {
        directory: Some(directory.0.to_string_lossy().into_owned()),
    };
    socket.incoming.send(open).unwrap();
    let later = local.events(Some(envelope.seq - 1));
    drop(socket);
    let mut later = later;
    assert!(matches!(
        later.frames.recv().await,
        Some(Frame::Control(Control::Hello { .. }))
    ));
    assert!(
        matches!(later.frames.recv().await, Some(Frame::Event(replayed)) if replayed.seq == envelope.seq),
        "a cursor replays what it missed"
    );
}

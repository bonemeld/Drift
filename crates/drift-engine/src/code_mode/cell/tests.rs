use super::*;
use std::time::Duration;

fn echo() -> Vec<Reach> {
    vec![Reach {
        name: "echo".into(),
        tool: "echo".into(),
        description: "Echoes".into(),
        bare: Some("text".into()),
    }]
}

fn start(source: &str) -> Cell {
    Cell::start(source.into(), &echo(), Arc::default())
}

async fn next(cell: &Cell) -> Event {
    let mut events = cell.events.lock().await;
    tokio::time::timeout(Duration::from_secs(10), events.recv())
        .await
        .expect("the cell went quiet")
        .expect("the cell's channel closed")
}

fn text(text: &str) -> Event {
    Event::Text(text.into())
}

#[tokio::test]
async fn output_is_stringified_as_codex_does_and_console_is_gone() {
    let cell = start("text('hi'); text({ a: 1 }); text(undefined); text(typeof console); text(ALL_TOOLS[0].name);");

    for expected in ["hi", r#"{"a":1}"#, "undefined", "undefined", "echo"] {
        assert_eq!(next(&cell).await, text(expected));
    }
    assert_eq!(next(&cell).await, Event::Done(Ending::Completed));
}

#[tokio::test]
async fn a_nested_call_resolves_with_its_text_and_rejects_with_its_error() {
    let cell = start(
        "text(await tools.echo('x'));\ntry { await tools.echo({ text: 'y' }); } catch (error) { text(error.message); }",
    );

    let call = next(&cell).await;
    assert_eq!(
        call,
        Event::Call {
            id: 1,
            tool: "echo".into(),
            input: r#"{"text":"x"}"#.into()
        }
    );
    cell.settle(1, Ok("got x".into()));
    assert_eq!(next(&cell).await, text("got x"));
    assert!(matches!(next(&cell).await, Event::Call { id: 2, .. }));
    cell.settle(2, Err("refused".into()));
    assert_eq!(next(&cell).await, text("refused"));
    assert_eq!(next(&cell).await, Event::Done(Ending::Completed));
}

#[tokio::test]
async fn calls_started_together_run_together() {
    let cell = start("const [a, b] = await Promise.all([tools.echo('a'), tools.echo('b')]); text(a + b);");

    assert!(matches!(next(&cell).await, Event::Call { id: 1, .. }));
    assert!(matches!(next(&cell).await, Event::Call { id: 2, .. }));
    cell.settle(2, Ok("B".into()));
    cell.settle(1, Ok("A".into()));
    assert_eq!(next(&cell).await, text("AB"));
}

#[tokio::test]
async fn a_throw_or_a_syntax_error_fails_the_script_with_its_message() {
    let thrown = start("throw new Error('boom');");
    let Event::Done(Ending::Failed(error)) = next(&thrown).await else {
        panic!("the script should fail");
    };
    assert!(error.starts_with("Error: boom"), "{error}");

    let broken = start("let = ;");
    assert!(matches!(next(&broken).await, Event::Done(Ending::Failed(error)) if error.contains("SyntaxError")));
}

#[tokio::test]
async fn timers_fire_in_order_and_do_not_keep_the_script_alive() {
    let cell = start(
        "setTimeout(() => text('never'), 60000);\nconst late = setTimeout(() => text('cleared'), 5); clearTimeout(late);\n\
         await new Promise((resolve) => setTimeout(() => { text('second'); resolve(); }, 20));\n\
         setTimeout(() => text('first'), 1);",
    );

    assert_eq!(next(&cell).await, text("second"));
    assert_eq!(next(&cell).await, Event::Done(Ending::Completed));
}

#[tokio::test]
async fn terminate_stops_a_script_that_never_yields() {
    let cell = start("text('spinning'); while (true) {}");

    assert_eq!(next(&cell).await, text("spinning"));
    cell.terminate();
    assert_eq!(next(&cell).await, Event::Done(Ending::Terminated));
}

#[tokio::test]
async fn exit_ends_the_script_as_completed_even_inside_a_try() {
    let cell = start("text('a'); try { exit(); } catch { text('caught'); while (true) {} } text('b');");

    assert_eq!(next(&cell).await, text("a"));
    let after = next(&cell).await;
    let after = if after == text("caught") {
        next(&cell).await
    } else {
        after
    };
    assert_eq!(after, Event::Done(Ending::Completed));
}

#[tokio::test]
async fn stored_values_outlive_the_cell_that_stored_them() {
    let stored = Arc::default();
    let first = Cell::start("store('seen', { n: 2 });".into(), &echo(), Arc::clone(&stored));
    assert_eq!(next(&first).await, Event::Done(Ending::Completed));

    let second = Cell::start(
        "text(load('seen').n + 1); text(load('missing'));".into(),
        &echo(),
        stored,
    );
    assert_eq!(next(&second).await, text("3"));
    assert_eq!(next(&second).await, text("undefined"));
}

#[tokio::test]
async fn images_notices_and_yields_reach_the_driver() {
    let cell = start(
        "image('data:image/png;base64,AAAA'); image({ type: 'image', data: 'BBBB', mimeType: 'image/jpeg' });\n\
         notify('halfway'); yield_control(); text('after');",
    );

    let image = |mime: &str, data: &str| Event::Image {
        mime: mime.into(),
        data: data.into(),
    };
    assert_eq!(next(&cell).await, image("image/png", "AAAA"));
    assert_eq!(next(&cell).await, image("image/jpeg", "BBBB"));
    assert_eq!(next(&cell).await, Event::Notify("halfway".into()));
    assert_eq!(next(&cell).await, Event::Yield);
    assert_eq!(next(&cell).await, text("after"));

    let bad = start("image('https://example.com/a.png');");
    assert!(matches!(next(&bad).await, Event::Done(Ending::Failed(error)) if error.contains("TypeError")));
}

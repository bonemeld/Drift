use super::*;

fn exec(id: &str, source: &str) -> Vec<Chunk> {
    call(id, "exec", &json!({ "input": source }))
}

async fn code_mode_harness() -> Harness {
    let h = harness().await;
    mutate_model(&h, |model| model.code_mode = true);
    std::fs::write(h._dir.join("ws").join("a.txt"), "hello from a\n").unwrap();

    h
}

#[tokio::test]
async fn a_script_calls_tools_as_the_turn_and_the_model_sees_only_its_result() {
    let h = code_mode_harness().await;
    let source = "const [found, missing] = await Promise.allSettled([tools.read({ path: 'a.txt' }), tools.read('nope.txt')]);\n\
                  text(found.value.includes('hello from a'));\ntext(missing.status + ': ' + (missing.reason instanceof Error));";
    h.provider.push(exec("call_x", source)).push(text("done"));
    h.engine.submit(&h.session.id, prompt("read it")).await.await_ok();
    until_idle(&h).await;

    let messages = transcript(&h);
    let parts = &messages[1].parts;
    let script = tool(&parts[0]);
    assert_eq!((script.name, script.status), ("exec", ToolStatus::Done));
    let output = script.output.unwrap();
    assert!(output.starts_with("Script completed\nWall time "), "{output}");
    assert!(output.ends_with("Output:\ntrue\nrejected: true"), "{output}");
    assert_eq!(
        script.metadata.and_then(|metadata| metadata.state.as_deref()),
        Some("completed")
    );

    let nested: Vec<_> = parts[1..].iter().map(tool).collect();
    assert_eq!(nested.len(), 2);
    assert!(nested.iter().all(|call| call.name == "read"));
    assert!(
        nested
            .iter()
            .all(|call| call.metadata.and_then(|metadata| metadata.cell.as_deref()) == Some("call_x"))
    );
    let statuses: Vec<ToolStatus> = nested.iter().map(|call| call.status).collect();
    assert!(statuses.contains(&ToolStatus::Done) && statuses.contains(&ToolStatus::Error));
    assert_eq!(
        nested[1].input,
        &json!({ "path": "nope.txt" }),
        "a bare string fills the one string field"
    );

    let requests = h.provider.requests.lock().unwrap();
    let offered: Vec<&str> = requests[0].tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(&offered[..2], ["exec", "wait"]);
    assert!(
        !offered.contains(&"read") && !offered.contains(&"tool_search"),
        "{offered:?}"
    );
    let replayed = format!("{:?}", requests[1].messages);
    assert!(
        replayed.contains("call_x") && !replayed.contains("call_x_1"),
        "nested calls stay out of the replay"
    );
}

#[tokio::test]
async fn a_script_can_reread_a_page_that_an_earlier_script_consumed_privately() {
    let h = code_mode_harness().await;
    h.provider
        .push(exec("probe", "text(Boolean(await tools.read('a.txt')))"))
        .push(exec("show", "text(await tools.read('a.txt'))"))
        .push(text("done"));
    h.engine
        .submit(&h.session.id, prompt("check then read"))
        .await
        .await_ok();
    until_idle(&h).await;

    let requests = h.provider.requests.lock().unwrap();
    assert!(!format!("{:?}", requests[1].messages).contains("hello from a"));
    assert!(format!("{:?}", requests[2].messages).contains("1: hello from a"));
}

#[tokio::test]
async fn a_script_that_runs_long_yields_and_wait_picks_it_up() {
    let h = code_mode_harness().await;
    let source = "// @exec: {\"yield_time_ms\": 50}\ntext('early');\nawait new Promise((resolve) => setTimeout(resolve, 400));\ntext('late');";
    h.provider
        .push(exec("call_x", source))
        .push(call(
            "call_w",
            "wait",
            &json!({ "cell_id": "1", "yield_time_ms": 5000 }),
        ))
        .push(text("done"));
    h.engine.submit(&h.session.id, prompt("go")).await.await_ok();
    until_idle(&h).await;

    let messages = transcript(&h);
    let first = tool(&messages[1].parts[0]);
    let first = first.output.unwrap();
    assert!(
        first.starts_with("Script running with cell ID 1\n") && first.ends_with("Output:\nearly"),
        "{first}"
    );
    let waited = tool(&messages[2].parts[0]);
    let waited = waited.output.unwrap();
    assert!(
        waited.starts_with("Script completed\n") && waited.ends_with("Output:\nlate"),
        "{waited}"
    );
}

#[tokio::test]
async fn a_failing_script_reports_its_error_and_an_unknown_cell_is_refused() {
    let h = code_mode_harness().await;
    h.provider
        .push(exec("call_x", "text('before');\nnull.boom;"))
        .push(call("call_w", "wait", &json!({ "cell_id": "9" })))
        .push(text("done"));
    h.engine.submit(&h.session.id, prompt("go")).await.await_ok();
    until_idle(&h).await;

    let messages = transcript(&h);
    let failed = tool(&messages[1].parts[0]);
    assert_eq!(failed.status, ToolStatus::Error);
    let output = failed.output.unwrap();
    assert!(
        output.starts_with("Script failed\n") && output.contains("Output:\nbefore\nScript error:\nTypeError"),
        "{output}"
    );
    let unknown = tool(&messages[2].parts[0]);
    assert_eq!(
        (unknown.status, unknown.output),
        (ToolStatus::Error, Some("No exec cell with ID 9 is running."))
    );
}

#[tokio::test]
async fn checks_on_what_a_script_wrote_reach_the_model_in_its_result() {
    let h = code_mode_harness().await;
    allow_edits_and_project_commands(&h);
    let (shell, flag, check) = if cfg!(windows) {
        ("cmd", "/c", "echo 2 type errors & exit 1")
    } else {
        ("sh", "-c", "echo 2 type errors; exit 1")
    };
    let config = json!({ "checks": { "types": { "command": [shell, flag, check], "extensions": [".ts"] } } });
    std::fs::write(h._dir.join("ws/drift.json"), config.to_string()).unwrap();
    let source = "await tools.write({ path: 'a.ts', content: 'let a = 1\\n' });\ntext('wrote');";
    h.provider.push(exec("call_x", source)).push(text("done"));
    h.engine.submit(&h.session.id, prompt("write")).await.await_ok();
    until_idle(&h).await;

    let messages = transcript(&h);
    let script = tool(&messages[1].parts[0]);
    let output = script.output.unwrap();
    assert!(
        output.contains("Output:\nwrote\n") && output.contains("[types]\n2 type errors"),
        "{output}"
    );
}

#[tokio::test]
async fn stop_ends_a_script_that_never_finishes() {
    let h = code_mode_harness().await;
    allow_edits_and_project_commands(&h);
    let source = "text('spinning');\nawait tools.write({ path: 'started.txt', content: 'x' });\nwhile (true) {}";
    h.provider.push(exec("call_x", source));
    h.engine.submit(&h.session.id, prompt("spin")).await.await_ok();
    let started = h._dir.join("ws").join("started.txt");
    while !started.exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    h.engine.abort(&h.session.id);
    until_idle(&h).await;

    let messages = transcript(&h);
    let script = tool(&messages[1].parts[0]);
    let output = script.output.unwrap();
    assert!(
        output.starts_with("Script terminated\n") && output.ends_with("Output:\nspinning"),
        "{output}"
    );
}

/// A shell line that writes `name`, then waits for all three files: run one after another, the first never ends.
fn meeting_write(name: &str) -> String {
    match crate::tool::bash::Bash::detect().shell() {
        crate::tool::bash::Shell::Bash(_) => format!(
            "echo done > {name}; while [ ! -e one.txt ] || [ ! -e two.txt ] || [ ! -e three.txt ]; do sleep 0.05; done; echo together"
        ),
        crate::tool::bash::Shell::PowerShell(_) => format!(
            "Set-Content {name} done; while (!(Test-Path one.txt) -or !(Test-Path two.txt) -or !(Test-Path three.txt)) {{ Start-Sleep -Milliseconds 50 }}; 'together'"
        ),
    }
}

#[tokio::test]
async fn shell_writes_in_a_script_run_together_and_share_one_undo_record() {
    let h = code_mode_harness().await;
    let calls = json!([
        meeting_write("one.txt"),
        meeting_write("two.txt"),
        meeting_write("three.txt")
    ]);
    let source = format!(
        "const said = await Promise.all({calls}.map((command) => tools.bash(command)));\ntext(said.filter((one) => one.includes('together')).length);"
    );
    h.provider.push(exec("call_x", &source)).push(text("done"));
    h.engine.submit(&h.session.id, prompt("write three")).await.await_ok();
    until_idle(&h).await;

    let messages = transcript(&h);
    let output = tool(&messages[1].parts[0]).output.unwrap();
    assert!(output.ends_with("Output:\n3"), "{output}");
    let recorded: Vec<Vec<String>> = messages[1].parts[1..]
        .iter()
        .filter_map(|row| tool(row).metadata?.changes.clone())
        .map(|changes| changes.into_iter().map(|change| change.path).collect())
        .collect();
    assert_eq!(recorded.len(), 1, "one record for the group: {recorded:?}");
    let mut files = recorded[0].clone();
    files.sort();
    assert_eq!(files, ["one.txt", "three.txt", "two.txt"]);
}

/// A shell line that waits until `flag` exists, then says so.
fn wait_for(flag: &str) -> String {
    match crate::tool::bash::Bash::detect().shell() {
        crate::tool::bash::Shell::Bash(_) => format!("while [ ! -e {flag} ]; do sleep 0.05; done; echo arrived"),
        crate::tool::bash::Shell::PowerShell(_) => {
            format!("while (!(Test-Path {flag})) {{ Start-Sleep -Milliseconds 50 }}; 'arrived'")
        }
    }
}

#[tokio::test]
async fn a_yield_hands_back_on_time_while_the_scripts_calls_run_on() {
    let h = code_mode_harness().await;
    let source = format!(
        "// @exec: {{\"yield_time_ms\": 200}}\nconst said = await tools.bash({});\ntext(said.includes('arrived') ? 'arrived' : said);",
        json!(wait_for("flag"))
    );
    h.provider
        .push(exec("call_x", &source))
        .push(call(
            "call_w",
            "wait",
            &json!({ "cell_id": "1", "yield_time_ms": 20000 }),
        ))
        .push(text("done"));
    h.engine.submit(&h.session.id, prompt("go")).await.await_ok();

    let yielded = loop {
        let messages = transcript(&h);
        if let Some(output) = messages.get(1).and_then(|message| tool(&message.parts[0]).output) {
            break (output.to_string(), tool(&messages[1].parts[1]).status);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(
        yielded.0.starts_with("Script running with cell ID 1\n"),
        "{}",
        yielded.0
    );
    assert!(
        matches!(yielded.1, ToolStatus::Pending | ToolStatus::Running),
        "the script's call runs on past the yield: {:?}",
        yielded.1
    );
    std::fs::write(h._dir.join("ws").join("flag"), "").unwrap();
    until_idle(&h).await;

    let messages = transcript(&h);
    let waited = tool(&messages[2].parts[0]).output.unwrap();
    assert!(
        waited.starts_with("Script completed\n") && waited.ends_with("Output:\narrived"),
        "{waited}"
    );
}

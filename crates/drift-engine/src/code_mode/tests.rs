use super::script::MAX_CELLS;
use super::*;
use crate::tool::Tool;
use tokio_util::sync::CancellationToken;

struct Plain(ToolSpec);

impl Tool for Plain {
    fn spec(&self) -> ToolSpec {
        self.0.clone()
    }

    fn ask(&self, _ctx: &Context, _input: &Value) -> Option<Ask> {
        None
    }

    fn run<'a>(&'a self, _ctx: &'a Context, _input: Value) -> RunFuture<'a> {
        Box::pin(async { Ok(Output::new("", "")) })
    }
}

fn tool(name: &str, schema: Value) -> (ToolSpec, Arc<dyn Tool>) {
    let spec = ToolSpec {
        name: name.into(),
        description: format!("The {name} tool."),
        input_schema: schema,
    };

    (spec.clone(), Arc::new(Plain(spec)))
}

fn tools() -> Vec<(ToolSpec, Arc<dyn Tool>)> {
    let command =
        json!({ "type": "object", "properties": { "command": { "type": "string" } }, "required": ["command"] });
    vec![
        tool("question", json!({ "type": "object", "properties": {} })),
        tool("bash", command.clone()),
        tool("wait", command.clone()),
        tool(
            "mcp.big/search",
            json!({ "type": "object", "properties": { "q": { "type": "string" }, "n": { "type": "number" } } }),
        ),
    ]
}

#[test]
fn exec_and_wait_lead_and_only_tools_that_talk_to_people_stay_direct() {
    let deferred = BTreeSet::from(["mcp.big/search".to_string()]);
    let (offered, nested) = offer(tools(), &deferred);

    let names: Vec<&str> = offered.iter().map(|(spec, _)| spec.name.as_str()).collect();
    assert_eq!(
        names,
        ["exec", "wait", "bash", "mcp.big/search", "question"],
        "a tool named like `wait` gives way"
    );
    assert_eq!(
        nested,
        BTreeSet::from(["bash".to_string(), "mcp.big/search".to_string()])
    );

    let exec = &offered[0].0;
    assert!(exec.freeform().is_some());
    assert!(
        exec.description
            .starts_with("Run JavaScript code to orchestrate/compose tool calls\n")
    );
    assert!(exec.description.contains(
        "### `bash`\nThe bash tool.\n\nexec tool declaration:\n```ts\ndeclare const tools: { bash(args: { command: string; }): Promise<string>; };\n```"
    ));
    assert!(
        exec.description.contains("### `question`"),
        "direct tools are reachable from scripts too"
    );
    assert!(
        !exec.description.contains("mcp_big_search"),
        "deferred tools are only in ALL_TOOLS"
    );
    let Drive::Exec(reach) = offered[0].1.code_mode().unwrap() else {
        panic!("exec drives a script");
    };
    let search = reach.iter().find(|tool| tool.tool == "mcp.big/search").unwrap();
    assert_eq!((search.name.as_str(), search.bare.as_deref()), ("mcp_big_search", None));
    assert_eq!(
        reach.iter().find(|tool| tool.tool == "bash").unwrap().bare.as_deref(),
        Some("command")
    );
    assert!(matches!(offered[1].1.code_mode(), Some(Drive::Wait)));
}

#[test]
fn a_pragma_sets_the_budget_as_codex_reads_it() {
    let plain = parse_source("text(1)").unwrap();
    assert_eq!(
        (plain.code.as_str(), plain.yield_time_ms, plain.max_output_tokens),
        ("text(1)", None, None)
    );

    let pragma = parse_source("  // @exec: {\"yield_time_ms\": 120000, \"max_output_tokens\": 50}\ntext(1)").unwrap();
    assert_eq!(
        pragma,
        Source {
            code: "text(1)".into(),
            yield_time_ms: Some(120_000),
            max_output_tokens: Some(50)
        }
    );

    let refused = |input: &str| parse_source(input).unwrap_err();
    assert!(refused("  ").starts_with("exec expects raw JavaScript source text"));
    assert!(refused("// @exec: {}\n").contains("followed by JavaScript"));
    assert!(refused("// @exec: {\"timeout\": 1}\nx").contains("got `timeout`"));
    assert!(refused("// @exec: {\"yield_time_ms\": -1}\nx").contains("non-negative safe integer"));
    assert!(refused("// @exec: []\nx").contains("must be a JSON object"));
}

#[test]
fn a_session_keeps_a_bounded_set_of_cells() {
    let cells = Cells::default();
    let (first, _) = cells.start(
        "s",
        "await new Promise(() => {});".into(),
        &[],
        CancellationToken::new(),
    );
    for _ in 1..MAX_CELLS {
        cells.start(
            "s",
            "await new Promise(() => {});".into(),
            &[],
            CancellationToken::new(),
        );
    }
    assert!(cells.get("s", &first).is_some());

    let (newest, _) = cells.start("s", "1".into(), &[], CancellationToken::new());
    assert!(cells.get("s", &first).is_none(), "the oldest gives way");
    assert_eq!(newest, (MAX_CELLS + 1).to_string());
    cells.stop_all("s");
    assert!(cells.get("s", &newest).is_none());
}

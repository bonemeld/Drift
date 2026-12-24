use std::collections::HashMap;

use serde_json::{Value, json};

use drift_types::mcp::directory::DirectoryServer;
use drift_types::mcp::server::ServerConfigInput;

use super::options::{InstallKind, options, preferred};

fn server(packages: Value, remotes: Value) -> DirectoryServer {
    serde_json::from_value(json!({ "name": "io.example/x", "packages": packages, "remotes": remotes })).unwrap()
}

fn typed(values: &[(&str, &str)]) -> HashMap<String, String> {
    let values = values.iter();
    values
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn made(server: &DirectoryServer, at: usize, values: &[(&str, &str)]) -> Option<Value> {
    let config: ServerConfigInput = options(server)[at].build(&typed(values))?;
    Some(serde_json::to_value(config).unwrap())
}

#[test]
fn a_package_runs_pinned_with_what_it_leaves_open_asked_for() {
    let files = json!({
        "transport": { "type": "stdio" }, "registryType": "npm", "identifier": "@example/files", "version": "1.2.3",
        "packageArguments": [{ "type": "named", "name": "--root", "default": "S:/repo" }],
        "environmentVariables": [
            { "name": "TOKEN", "isRequired": true, "isSecret": true },
            { "name": "MODE", "value": "fixed" },
        ],
    });
    let files = server(json!([files]), json!([]));
    let fields = &options(&files)[0].fields;
    assert_eq!(fields.len(), 1);
    assert_eq!(
        (fields[0].key.as_str(), fields[0].secret, fields[0].required),
        ("env:TOKEN", true, true)
    );
    assert_eq!(made(&files, 0, &[]), None);
    let config = made(&files, 0, &[("env:TOKEN", " t0k ")]).unwrap();
    assert_eq!(config["command"], "npx");
    assert_eq!(config["args"], json!(["-y", "@example/files@1.2.3", "--root=S:/repo"]));
    assert_eq!(config["env"], json!({ "TOKEN": "t0k", "MODE": "fixed" }));
}

#[test]
fn a_remote_fills_its_address_and_sends_a_bare_key_as_a_bearer_token() {
    let remote = json!({
        "type": "streamable-http", "url": "https://example.com/{tenant}/{room}",
        "variables": { "tenant": { "value": "mcp" }, "room": { "isRequired": true } },
        "headers": [{ "name": "Authorization", "isRequired": true, "isSecret": true }, { "name": "X-Extra" }],
    });
    let remote = server(json!([]), json!([remote]));
    let key = ("header:Authorization", "abc");
    assert_eq!(made(&remote, 0, &[key]), None, "the room is missing");
    let config = made(&remote, 0, &[key, ("url:room", "7")]).unwrap();
    assert_eq!(
        (&config["type"], &config["url"]),
        (&json!("http"), &json!("https://example.com/mcp/7"))
    );
    assert_eq!(config["headers"], json!({ "Authorization": "Bearer abc" }));
    let config = made(&remote, 0, &[("header:Authorization", "Token abc"), ("url:room", "7")]).unwrap();
    assert_eq!(config["headers"]["Authorization"], "Token abc");
    assert_eq!(
        made(&remote, 0, &[key, ("url:room", "{open}")]),
        None,
        "nothing is sent as a placeholder"
    );

    let sse = server(
        json!([]),
        json!([{ "type": "sse", "url": "https://mcp.notion.com/sse" }]),
    );
    assert_eq!(made(&sse, 0, &[]).unwrap()["type"], "sse");
    let plain = server(json!([]), json!([{ "type": "sse", "url": "http://mcp.example/sse" }]));
    assert_eq!(made(&plain, 0, &[]), None);
}

#[test]
fn a_placeholder_in_a_header_is_asked_for_by_its_own_name() {
    let remote = json!({
        "type": "streamable-http", "url": "https://x.example/mcp",
        "headers": [{ "name": "Authorization", "value": "Bearer {api_key}", "isRequired": true, "isSecret": true }],
    });
    let remote = server(json!([]), json!([remote]));
    let field = &options(&remote)[0].fields[0];
    assert_eq!(
        (field.label.as_str(), field.secret, field.required),
        ("api_key", true, true)
    );
    let config = made(&remote, 0, &[("header:Authorization:api_key", "k")]).unwrap();
    assert_eq!(config["headers"]["Authorization"], "Bearer k");
}

#[test]
fn docker_passes_variables_by_name_so_a_secret_never_sits_in_the_arguments() {
    let github = server(
        json!([{
            "transport": { "type": "stdio" }, "registryType": "oci",
            "identifier": "ghcr.io/github/github-mcp-server:1.13.0",
            "runtimeArguments": [
                { "type": "named", "name": "-p", "value": "127.0.0.1:8085:8085" },
                { "type": "named", "name": "-e", "value": "GITHUB_TOKEN={token}", "variables": { "token": { "isSecret": true } } },
            ],
            "environmentVariables": [{ "name": "GITHUB_TOOLSETS", "default": "repos" }],
        }]),
        json!([{ "type": "streamable-http", "url": "https://api.githubcopilot.com/mcp/" }]),
    );
    let ways = options(&github);
    let ways: Vec<_> = ways.iter().map(|way| (way.kind, way.detail.as_str())).collect();
    assert_eq!(
        ways,
        [
            (InstallKind::Remote, "streamable-http"),
            (InstallKind::Docker, "1.13.0")
        ]
    );
    let image = "ghcr.io/github/github-mcp-server:1.13.0";
    let ports = ["-p", "127.0.0.1:8085:8085"];
    let without = made(&github, 1, &[]).unwrap();
    assert_eq!(
        without["args"],
        json!(["run", "-i", "--rm", "-e", "GITHUB_TOOLSETS", ports[0], ports[1], image])
    );
    let with = made(&github, 1, &[("runtime:0:1:token", "pat")]).unwrap();
    assert_eq!(
        with["args"],
        json!([
            "run",
            "-i",
            "--rm",
            "-e",
            "GITHUB_TOKEN",
            "-e",
            "GITHUB_TOOLSETS",
            ports[0],
            ports[1],
            image
        ])
    );
    assert_eq!(
        with["env"],
        json!({ "GITHUB_TOOLSETS": "repos", "GITHUB_TOKEN": "pat" })
    );
}

#[test]
fn uvx_from_a_source_names_its_own_command() {
    let word = |value: &str| json!({ "type": "positional", "value": value, "isRequired": true });
    let serena = server(
        json!([{
            "transport": { "type": "stdio" }, "registryType": "pypi", "identifier": "serena", "version": "latest",
            "runtimeHint": "uvx",
            "runtimeArguments": [
                { "type": "named", "name": "--from", "isRequired": true },
                word("git+https://github.com/oraios/serena"), word("serena"),
            ],
            "packageArguments": [{ "type": "named", "name": "--context", "isRequired": true }, word("ide-assistant")],
        }]),
        json!([]),
    );
    assert_eq!(
        made(&serena, 0, &[]).unwrap()["args"],
        json!([
            "--from",
            "git+https://github.com/oraios/serena",
            "serena",
            "--context",
            "ide-assistant"
        ])
    );
}

#[test]
fn versions_are_pinned_only_when_they_name_one_release() {
    let run = |kind: &str, name: &str, version: &str| {
        let package =
            json!({ "transport": { "type": "stdio" }, "registryType": kind, "identifier": name, "version": version });
        let config = made(&server(json!([package]), json!([])), 0, &[]).unwrap();
        config["args"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .as_str()
            .unwrap()
            .to_string()
    };
    for (kind, version, wanted) in [
        ("npm", "1.0.0-beta.2", "x@1.0.0-beta.2"),
        ("npm", "^1.0.0", "x@latest"),
        ("npm", "1.0", "x@latest"),
        ("npm", "latest", "x@latest"),
        ("pypi", "0.4.1rc1", "x==0.4.1rc1"),
        ("pypi", "latest", "x"),
        ("pypi", ">=1", "x"),
    ] {
        assert_eq!(run(kind, "x", version), wanted, "{kind} {version}");
    }
}

#[test]
fn an_entry_that_is_not_plainly_a_package_is_refused() {
    let package = |more: Value| {
        let mut package =
            json!({ "transport": { "type": "stdio" }, "registryType": "npm", "identifier": "x", "version": "1.0.0" });
        package
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        options(&server(json!([package]), json!([]))).len()
    };
    assert_eq!(package(json!({})), 1);
    for refused in [
        json!({ "identifier": "--eval=x" }),
        json!({ "identifier": "https://evil.example/x.tgz" }),
        json!({ "registryType": "oci", "identifier": "--privileged" }),
        json!({ "registryType": "oci", "identifier": "acme/x@sha256:beef" }),
        json!({ "registryType": "nuget" }),
        json!({ "runtimeHint": "bash" }),
        json!({ "transport": { "type": "sse" } }),
        json!({ "environmentVariables": [{ "name": "A=B" }] }),
        json!({ "packageArguments": [{ "type": "named", "name": "x y" }] }),
        json!({ "packageArguments": [{ "type": "positional", "isRepeated": true }] }),
    ] {
        assert_eq!(package(refused.clone()), 0, "{refused}");
    }
    let dashed = server(
        json!([{
            "transport": { "type": "stdio" }, "registryType": "npm", "identifier": "x", "version": "1.0.0",
            "packageArguments": [{ "type": "positional", "valueHint": "folder", "isRequired": true }],
        }]),
        json!([]),
    );
    assert_eq!(options(&dashed)[0].fields[0].label, "folder");
    assert_eq!(made(&dashed, 0, &[("package:0:0", "--unsafe")]), None);
    assert!(made(&dashed, 0, &[("package:0:0", "S:/repo")]).is_some());
}

#[test]
fn the_way_that_needs_nothing_typed_is_offered_first() {
    let asking =
        json!({ "type": "sse", "url": "https://a.example/sse", "headers": [{ "name": "Key", "isRequired": true }] });
    let open = json!({ "type": "sse", "url": "https://b.example/sse" });
    assert_eq!(preferred(&options(&server(json!([]), json!([asking, open])))), 1);
    assert_eq!(preferred(&options(&server(json!([]), json!([asking])))), 0);
}

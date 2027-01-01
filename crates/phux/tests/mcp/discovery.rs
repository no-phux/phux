use std::io::{BufRead, Write};
use std::process::{Command, ExitStatus, Stdio};

use serde_json::Value;

fn mcp() -> Command {
    let mut cmd = crate::runner::mcp();
    // Same service-manager exports a live pane inherits (phux-lru0).
    for key in [
        "PHUX_SOCKET",
        "PHUX_WS_TOKENS",
        "PHUX_WS_TLS_CERT",
        "PHUX_WS_TLS_KEY",
        "PHUX_SERVICE_MANAGED",
        "PHUX_SHARE_KEY",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

fn run(args: &[&str]) -> std::process::Output {
    mcp().args(args).output().expect("run phux mcp")
}

#[test]
fn skill_is_the_compiled_source_and_help_discovers_it() {
    let output = run(&["--skill"]);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(
        output.stdout,
        include_bytes!("../../../../.agents/skills/using-phux-mcp/SKILL.md")
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains(concat!(
        "  version: \"",
        env!("CARGO_PKG_VERSION"),
        "\" # x-release-please-version"
    )));

    let help = run(&["--help"]);
    assert!(help.status.success());
    assert!(help.stderr.is_empty());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--skill"));
    assert!(String::from_utf8_lossy(&help.stdout).contains("--schema"));
}

/// `--schema` says what every tool answers; the live list leaves that out for
/// those that ask the server.
#[test]
fn schema_is_the_live_list_with_every_answer() {
    let schema = run(&["--schema"]);
    assert!(schema.status.success());
    assert!(schema.stderr.is_empty());
    let mut schema: Value = serde_json::from_slice(&schema.stdout).unwrap();

    let mut child = mcp()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn MCP server");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n")
        .unwrap();
    let served = child.wait_with_output().unwrap();
    assert!(served.status.success());
    assert!(served.stderr.is_empty());
    let response: Value = serde_json::from_slice(&served.stdout).unwrap();
    let listed = response["result"]["tools"].as_array().unwrap();
    for (tool, listed) in schema.as_array_mut().unwrap().iter_mut().zip(listed) {
        let answer = tool.as_object_mut().unwrap().remove("outputSchema");
        if let Some(said) = listed.get("outputSchema") {
            assert_eq!(answer.as_ref(), Some(said));
            tool["outputSchema"] = said.clone();
        }
    }
    assert_eq!(schema.as_array(), Some(listed));
}

/// The served catalog against a checked-in golden: tool order, schemas, and
/// derived hints are an MCP contract. Comparing two renders of the same
/// catalog cannot catch a reorder; this pins the catalog.
///
/// The comparison is on parsed JSON, not bytes: the key order inside an object
/// is not part of the contract. Array order, including the tool order, is
/// still compared.
///
/// It says what the tools give that the integrations read, for their types are
/// made from it. `tools/list` leaves that out.
///
/// The catalog is that of phux in Blood, which says more than the one in Rust.
#[test]
fn schema_matches_the_catalog_golden() {
    if std::env::var_os("PHUX_TEST_CLI").is_none() {
        return;
    }
    let schema = mcp()
        .env("PHUX_SOCKET", "/nowhere/phux2.sock")
        .args(["--schema"])
        .output()
        .expect("schema");
    assert!(schema.status.success());
    assert!(schema.stderr.is_empty());
    let served: Value = serde_json::from_slice(&schema.stdout).unwrap();
    // One compact tool object per line, in catalog order.
    let golden: Value = include_str!("../../../phux-mcp/tests/golden/catalog.json")
        .lines()
        .map(|tool| serde_json::from_str::<Value>(tool).unwrap())
        .collect();
    assert!(
        served == golden,
        "`phux mcp --schema` drifted from crates/phux-mcp/tests/golden/catalog.json; regenerate it with \
         `target/blood/phux mcp --schema | jq -c '.[]' > \
         crates/phux-mcp/tests/golden/catalog.json` only for an intended catalog change"
    );
}

#[test]
fn standalone_modes_reject_ambiguity_and_unknown_arguments() {
    for args in [&["--skill", "--schema"][..], &["unknown"][..]] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--skill"));
    }

    let version = run(&["--version"]);
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout),
        concat!("phux-mcp ", env!("CARGO_PKG_VERSION"), "\n")
    );
}

#[test]
fn a_share_key_that_says_nothing_starts_nothing() {
    for key in ["", " \t\n"] {
        for args in [&["--schema"][..], &[]] {
            let output = mcp()
                .env("PHUX_SHARE_KEY", key)
                .args(args)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2), "{key:?} {args:?}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains("refusing to start"), "{stderr}");
            assert!(output.stdout.is_empty(), "{key:?} {args:?}");
        }
    }
}

#[test]
fn a_share_key_rejects_a_caller_supplied_socket() {
    let (status, stdout, stderr) = mcp_rpc(
        "sandbox-share-key",
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"phux_share_ls","arguments":{"name":"notes","socket":"/tmp/not-the-owner-socket"}}}"#,
    );
    assert!(status.success(), "{stderr}");
    assert_eq!(status.code(), Some(0), "{stderr}");
    let response: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(response["result"]["isError"], true);
    let error = &response["result"]["structuredContent"]["error"];
    assert_eq!(error["code"], "tool_error");
    assert_eq!(
        error["message"],
        "a share key cannot set `socket`; share calls use this process's owner socket"
    );
    assert!(!stdout.contains("phux_kill"));
}

/// An agent in a sandbox has the tools for shares, and none of the owner's.
#[test]
fn a_share_key_leaves_the_tools_for_shares() {
    let schema = mcp()
        .env("PHUX_SHARE_KEY", "sandbox-share-key")
        .arg("--schema")
        .output()
        .unwrap();
    let served: Value = serde_json::from_slice(&schema.stdout).unwrap();
    let served = served.as_array().unwrap().iter();
    let served: Vec<_> = served.filter_map(|tool| tool["name"].as_str()).collect();
    assert!(served.contains(&"phux_share_read"), "{served:?}");
    let may = |tool: &&str| tool.starts_with("phux_share_") || **tool == *"phux_operation_status";
    assert!(served.iter().all(may), "{served:?}");
    for (tool, args) in [
        ("phux_kill", r#"{"target":"@1","confirm":true}"#),
        ("phux_share_changes", r#"{"name":"notes"}"#),
    ] {
        assert!(!served.contains(&tool));
        let line = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{tool}","arguments":{args}}}}}"#
        );
        let (_, said, _) = mcp_rpc("sandbox-share-key", &line);
        let said: Value = serde_json::from_str(said.trim()).unwrap();
        let error = &said["result"]["structuredContent"]["error"];
        assert_eq!(error["code"], "share_key_only", "{said}");
    }
}

/// One JSON-RPC line, with stdin held open until the reply is read.
fn mcp_rpc(share_key: &str, line: &str) -> (ExitStatus, String, String) {
    let mut child = mcp()
        .env("PHUX_SHARE_KEY", share_key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn MCP");
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut stderr_pipe = child.stderr.take().unwrap();
    let stderr_thread = std::thread::spawn(move || {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut stderr_pipe, &mut text).unwrap();
        text
    });
    stdin.write_all(line.as_bytes()).unwrap();
    stdin.write_all(b"\n").unwrap();
    stdin.flush().unwrap();
    let mut response_line = String::new();
    std::io::BufReader::new(stdout)
        .read_line(&mut response_line)
        .unwrap();
    drop(stdin);
    let status = child.wait().unwrap();
    (status, response_line, stderr_thread.join().unwrap())
}

#[test]
fn out_of_band_diagnostics_use_plain_labels_even_when_color_is_forced() {
    let output = mcp()
        .arg("unknown")
        .env("CLICOLOR_FORCE", "1")
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .output()
        .expect("run invalid MCP invocation");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("phux: error: mcp: "));
    assert!(stderr.contains("\n  hint: Try `phux-mcp --help` for usage.\n"));
    assert!(!output.stderr.contains(&0x1b));

    let schema = run(&["--schema"]);
    let forced = mcp()
        .arg("--schema")
        .env("CLICOLOR_FORCE", "1")
        .env_remove("NO_COLOR")
        .output()
        .expect("run MCP catalog under forced color");
    assert!(forced.status.success());
    assert_eq!(forced.stdout, schema.stdout);
    assert!(forced.stderr.is_empty());
}

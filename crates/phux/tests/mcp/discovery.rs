use std::io::Write;
use std::process::{Command, Stdio};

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
        assert!(answer.is_some(), "{tool}");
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
/// It names what each tool answers, for the types of the integrations are made
/// from it. `tools/list` leaves that out.
#[test]
fn schema_matches_the_catalog_golden() {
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
         `cargo run -p phux -- mcp --schema | jq -c '.[]' > \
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

/// It was to serve the tools of one share, and never those of the owner.
#[test]
fn a_share_key_starts_nothing() {
    for key in ["sandbox-share-key", "", " \t\n"] {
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

/// One JSON-RPC line, with stdin held open until the reply is read.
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

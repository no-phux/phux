//! The CLI/MCP parity gate (R4): every agent-facing CLI verb is reachable as
//! an MCP tool, every tool names the verb it mirrors (or why it has none),
//! and every tool's annotations are its row's.
//!
//! The table under test is `phux_mcp::tool_table`, which the
//! adapter annotates its catalog from and the generated
//! `docs/reference/parity.md` renders. It is checked against:
//!
//! - the live catalog, from `phux mcp --schema` (the bytes `tools/list`
//!   serves, per `schema_is_exactly_the_live_tools_list_catalog`);
//! - the CLI grammar, from `docs/reference/cli.md`, which the `phux` crate's
//!   freshness test renders from the usage spec and byte-pins, so it is the
//!   grammar and not a hand-kept list;
//! - the "Commands agents use" list in `docs/agents.md`, independently of the tool table;
//! - [`AGENT_FACING`], a fixed coverage floor so shrinking the guide cannot
//!   silently erase existing agent verbs, including mail and claim renew.

use std::collections::BTreeSet;

use serde_json::Value;

use phux_mcp::tool_table::{self, CLI_ONLY, Exec, Surface, TOOLS};

fn repo_file(relative: &str) -> String {
    let path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("the test runner sets CARGO_MANIFEST_DIR"),
    )
    .join("../..")
    .join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("reading {relative}: {err}"))
}

/// The live tool catalog, exactly as `tools/list` serves it.
fn catalog() -> Vec<Value> {
    let output = crate::runner::mcp()
        .arg("--schema")
        .env_remove("PHUX_SOCKET")
        .env_remove("PHUX_SHARE_KEY")
        .output()
        .expect("run phux mcp --schema");
    assert!(output.status.success(), "phux mcp --schema failed");
    let catalog: Value = serde_json::from_slice(&output.stdout).expect("schema is JSON");
    catalog.as_array().expect("catalog is an array").clone()
}

/// Every `phux` invocation path in the generated CLI reference, without the
/// leading `phux ` (`ls`, `agent wait`, `resource show`).
fn cli_verbs() -> BTreeSet<String> {
    repo_file("docs/reference/cli.md")
        .lines()
        .filter_map(|line| line.strip_prefix("## `phux ")?.strip_suffix('`'))
        .map(str::to_owned)
        .collect()
}

/// The CLI verbs an agent is expected to drive: each needs an MCP tool or a
/// `CLI_ONLY` row saying why not. Add a verb here when you add one agents
/// should reach.
const AGENT_FACING: &[&str] = &[
    "agent answer",
    "agent prompt",
    "agent send-keys",
    "agent wait",
    "approvals",
    "ask",
    "channel",
    "config agents",
    "config run",
    "host add",
    "host ls",
    "host renew",
    "host upgrade",
    "kill",
    "launch",
    "logs",
    "ls",
    "mcp",
    "new",
    "play",
    "rec mark",
    "relaunch",
    "resize",
    "resource methods",
    "resource show",
    "resource wait",
    "restore",
    "rm",
    "run",
    "signal",
    "snapshot",
    "spawn",
    "status",
    "update",
    "wait",
    "watch",
    "whoami",
    "mail send",
    "mail read",
    "mail ack",
    "claim take",
    "claim renew",
    "claim release",
    "claim list",
];

/// Agent verbs indexed in the public guide, independent of the tool table.
fn agent_facing_verbs(cli: &BTreeSet<String>) -> BTreeSet<String> {
    let agents = repo_file("docs/agent-reference.md");
    let start = agents
        .find("\n## Commands agents use")
        .expect("agent-reference.md lists the commands agents use");
    let end = agents[start + 1..]
        .find("\n## ")
        .map_or(agents.len(), |offset| start + 1 + offset);
    let is_group = |path: &str| {
        cli.iter()
            .any(|other| other.starts_with(&format!("{path} ")))
    };
    agents[start..end]
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|token| !token.contains('\n'))
        .map(|token| {
            let token = token.split(" --").next().unwrap_or(token).trim();
            token.strip_prefix("phux ").unwrap_or(token).to_owned()
        })
        .filter(|token| cli.contains(token) && !is_group(token))
        .collect()
}

fn tool_verbs() -> BTreeSet<&'static str> {
    TOOLS
        .iter()
        .filter_map(|row| match row.surface {
            Surface::Cli(verb) => Some(verb),
            Surface::AutomationOnly(_) => None,
        })
        .collect()
}

/// (a) Every agent-facing CLI verb in the agent-reference.md command list has a tool, or an
/// explicit row saying why not.
#[test]
fn every_agent_facing_cli_verb_has_a_tool() {
    let cli = cli_verbs();
    let tools = tool_verbs();
    let documented = agent_facing_verbs(&cli);
    for verb in AGENT_FACING {
        assert!(
            documented.contains(*verb),
            "agent-reference.md lost the command {verb}"
        );
    }
    assert!(documented.len() >= AGENT_FACING.len());
    for verb in &documented {
        assert!(
            cli.contains(verb),
            "agent-reference.md names `phux {verb}`, which is not in the CLI grammar"
        );
        let exempt = CLI_ONLY.iter().any(|(name, _)| *name == verb);
        assert!(
            tools.contains(verb.as_str()) || exempt,
            "`phux {verb}` is agent-facing but no MCP tool mirrors it; add the tool, \
             or a CLI_ONLY row in crates/phux-mcp/src/tool_table/cli_only.rs saying why not"
        );
        assert!(
            !(tools.contains(verb.as_str()) && exempt),
            "`phux {verb}` has a tool and a CLI_ONLY row; drop the row"
        );
    }
    for (verb, reason) in CLI_ONLY {
        assert!(
            cli.contains(*verb),
            "CLI_ONLY names `phux {verb}`, not a CLI verb"
        );
        assert!(!reason.is_empty(), "CLI_ONLY `{verb}` needs a reason");
    }
}

/// (b) The table and the catalog agree tool for tool, and every tool names
/// a real CLI verb or says why it has none; every residue tool says why it
/// still runs the CLI.
#[test]
fn every_tool_names_its_verb_or_is_automation_only() {
    let cli = cli_verbs();
    let served: BTreeSet<String> = catalog()
        .iter()
        .map(|tool| tool["name"].as_str().expect("name").to_owned())
        .collect();
    let rows: BTreeSet<String> = TOOLS.iter().map(|row| row.name.to_owned()).collect();
    assert_eq!(rows.len(), TOOLS.len(), "a tool has two rows");
    assert_eq!(
        served, rows,
        "the tool table and the live catalog disagree; add or remove the row in \
         crates/phux-mcp/src/tool_table/mod.rs"
    );
    for row in TOOLS {
        match row.surface {
            Surface::Cli(verb) => assert!(
                cli.contains(verb),
                "{} mirrors `phux {verb}`, which is not in the CLI grammar",
                row.name
            ),
            Surface::AutomationOnly(reason) => {
                assert!(!reason.is_empty(), "{} needs a reason", row.name);
            }
        }
        if let Exec::Cli(reason) = row.exec {
            assert!(
                !reason.is_empty(),
                "residue tool {} needs a reason",
                row.name
            );
            assert!(
                matches!(row.surface, Surface::Cli(_)),
                "{} runs the CLI, so it must name the verb it runs",
                row.name
            );
        }
    }
}

/// (c) Each tool's served annotations are its row's.
#[test]
fn tool_annotations_are_the_rows() {
    for tool in catalog() {
        let name = tool["name"].as_str().expect("name");
        let row = tool_table::row(name).unwrap_or_else(|| panic!("{name} has no row"));
        assert_eq!(
            tool["inputSchema"]["properties"].get("confirm").is_some(),
            row.touches == tool_table::Touches::Ends,
            "{name} confirmation schema"
        );
        let hints = tool_table::hints(row.touches);
        let annotations = &tool["annotations"];
        assert_eq!(annotations["readOnlyHint"], hints.read_only, "{name}");
        assert_eq!(annotations["destructiveHint"], hints.destructive, "{name}");
    }
}

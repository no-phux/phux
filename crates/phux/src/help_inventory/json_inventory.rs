//! Every leaf verb either answers `--json` or is listed here with why not.

use crate::Cli;

/// A visible leaf (a command with no visible subcommands): its path and
/// whether it takes `--json`, its own or a global one an ancestor declares.
fn leaves(
    meta: &usage::spec::CommandMeta<'_>,
    path: &str,
    inherited: bool,
    out: &mut Vec<(String, bool)>,
) {
    let json_flag = |global_only: bool| {
        meta.flags.iter().any(|flag| {
            !flag.hide && flag.flag.longs.contains(&"json") && (!global_only || flag.flag.global)
        })
    };
    let visible: Vec<_> = meta
        .subcommands
        .iter()
        .filter(|sub| !sub.hide && sub.cmd.name != "help")
        .collect();
    if visible.is_empty() {
        out.push((path.to_owned(), inherited || json_flag(false)));
    }
    let passes_on = inherited || json_flag(true);
    for sub in visible {
        leaves(sub, &format!("{path} {}", sub.cmd.name), passes_on, out);
    }
}

/// Every visible leaf verb, with whether it takes `--json`.
pub(super) fn json_leaves() -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for sub in Cli::spec().root.subcommands {
        if sub.hide || sub.cmd.name == "help" {
            continue;
        }
        leaves(sub, &format!("phux {}", sub.cmd.name), false, &mut out);
    }
    out
}

/// Leaves whose only output is already one JSON document: a `--json` flag
/// would be a no-op.
const ALWAYS_JSON: &[&str] = &[
    "phux agent question-receipt",
    "phux agent questions",
    "phux agent respond-question",
    "phux api call",
    "phux api describe",
    "phux archive export",
    "phux fleet apply",
    "phux fleet assign",
    "phux fleet combine",
    "phux fleet keygen",
    "phux fleet recover",
    "phux fleet report",
    "phux fleet verify",
    "phux mail hook-context",
    "phux process create",
    "phux process operation",
    "phux process stop",
    "phux resource execution",
    "phux resource list",
    "phux terminal create",
    "phux terminal operation",
    "phux terminal run",
];

/// Leaves with no `--json`, each for a reason a document cannot serve.
const NO_JSON: &[(&str, &str)] = &[
    (
        "phux agent app run",
        "drives a live app surface until stopped",
    ),
    (
        "phux agent display run",
        "runs a command on a private display until it exits",
    ),
    ("phux agent doc folder", "a long-running document publisher"),
    (
        "phux agent doc notifications",
        "a long-running document publisher",
    ),
    ("phux agent doc serve", "a long-running document publisher"),
    (
        "phux agent surface standing",
        "a supervisor that runs until stopped",
    ),
    ("phux attach", "an interactive terminal client"),
    ("phux chat open", "an interactive terminal client"),
    ("phux chat run", "an interactive terminal client"),
    (
        "phux clipboard copy",
        "reads the text to copy from standard input",
    ),
    (
        "phux clipboard paste",
        "prints the clipboard's text as it is",
    ),
    ("phux completion", "prints a shell script"),
    ("phux config shell-integration", "prints a shell script"),
    (
        "phux credentials run",
        "execs a command with the credentials",
    ),
    ("phux credentials serve", "a long-running credential helper"),
    ("phux host attach", "an interactive terminal client"),
    ("phux lua types", "prints Lua Language Server definitions"),
    ("phux man", "prints a man page"),
    ("phux mcp", "speaks MCP over stdio"),
    ("phux mission keeper", "the work store's background process"),
    ("phux native attach", "an interactive native client"),
    ("phux native create", "an interactive native client"),
    (
        "phux omarchy keys",
        "a cheat sheet; `phux config keys --json` is the data",
    ),
    ("phux on", "streams `phux watch --json` lines to a command"),
    ("phux pick", "an interactive picker"),
    ("phux relay run", "a relay service that runs until stopped"),
    ("phux service logs", "a byte stream of the server log"),
    ("phux terminfo show", "prints the terminfo source"),
];

#[test]
fn every_leaf_offers_json_or_is_exempt() {
    let exempt = |path: &str| {
        ALWAYS_JSON.contains(&path) || NO_JSON.iter().any(|(exempt, _)| *exempt == path)
    };
    let leaves = json_leaves();
    let missing: Vec<&str> = leaves
        .iter()
        .filter(|(path, json)| !json && !exempt(path))
        .map(|(path, _)| path.as_str())
        .collect();
    assert!(missing.is_empty(), "no --json:\n{}", missing.join("\n"));
    // An exemption for a verb that gained `--json`, or no longer exists, is stale.
    let stale: Vec<&str> = ALWAYS_JSON
        .iter()
        .copied()
        .chain(NO_JSON.iter().map(|(path, _)| *path))
        .filter(|path| !leaves.iter().any(|(leaf, json)| leaf == path && !json))
        .collect();
    assert!(stale.is_empty(), "stale exemptions:\n{}", stale.join("\n"));
}

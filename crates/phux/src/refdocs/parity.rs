//! The generated CLI/MCP parity reference, rendered from the MCP tool table
//! (`crates/phux-mcp/src/tool_table/`).
//!
//! The same table annotates the adapter's catalog and is held to the live
//! catalog and the CLI grammar by the parity gate
//! (`crates/phux/tests/mcp/parity.rs`); this page is its human rendering.

use std::fmt::Write as _;

use super::Page;

use phux_mcp::tool_table::{self, CLI_ONLY, Exec, Surface, TOOLS};

/// Render `docs/reference/parity.md`.
pub(crate) fn page() -> Page {
    let mut body = String::from(
        "Every tool the MCP adapter (`phux mcp`) serves, the `phux` verb it \
         mirrors, and how it runs. `in-process` tools spawn no subprocess \
         and return the document the CLI verb prints, built by the same \
         `phux-client` function. A `CLI` tool runs the \
         canonical `phux` binary with argv, never a shell, for the reason \
         listed. On a phux 2.0 server every tool that asks the server runs \
         its verb that way. The parity gate holds this table to the live tool catalog \
         and the CLI grammar, so it cannot drift from the adapter.\n\n\
         | Tool | CLI verb | Runs | Read-only | Destructive |\n\
         |---|---|---|---|---|\n",
    );
    for row in TOOLS {
        let hints = tool_table::hints(row.touches);
        let _ = writeln!(
            body,
            "| `{}` | {} | {} | {} | {} |",
            row.name,
            verb(row.surface),
            match row.exec {
                Exec::InProcess => "in-process",
                Exec::Cli(_) => "CLI",
            },
            yes_no(hints.read_only),
            yes_no(hints.destructive),
        );
    }
    push_residue(&mut body);
    push_automation_only(&mut body);
    push_cli_only(&mut body);
    body.push_str(
        "\n## Annotation sources\n\nThe hints describe the most a tool can do. \
         Read-only tools change nothing. Destructive tools can end a process, disconnect clients, \
         release a held action, change files, send input or execute a program.\n\n\
         The adapter requires `confirm: true` where the CLI asks for `--yes`: `phux_kill`, \
         `phux_app_close`, `phux_rm`, `phux_detach`, `phux_signal` (interrupt, terminate or kill) \
         and `phux_approve` (approval only).\n",
    );

    Page {
        file: "parity.md",
        title: "CLI and MCP parity",
        summary: "Every MCP tool, the CLI verb it mirrors, how it runs, and its annotations.",
        lede: "Each MCP tool, the `phux` command it mirrors, and its read-only and destructive hints.",
        body,
    }
}

fn verb(surface: Surface) -> String {
    match surface {
        Surface::Cli(verb) => format!("`phux {verb}`"),
        Surface::AutomationOnly(_) => "none (automation only)".to_owned(),
    }
}

const fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn push_residue(body: &mut String) {
    body.push_str(
        "\n## Tools that run the CLI\n\nThese tools still run the `phux` binary as a \
         subprocess, bounded in time and output:\n\n",
    );
    for row in TOOLS {
        if let Exec::Cli(reason) = row.exec {
            let _ = writeln!(body, "- `{}`: {reason}.", row.name);
        }
    }
}

fn push_automation_only(body: &mut String) {
    body.push_str("\n## Automation-only tools\n\n");
    for row in TOOLS {
        if let Surface::AutomationOnly(reason) = row.surface {
            let _ = writeln!(body, "- `{}`: {reason}.", row.name);
        }
    }
}

fn push_cli_only(body: &mut String) {
    body.push_str(
        "\n## CLI verbs without a tool\n\nAgent-facing verbs that have no MCP \
         tool yet:\n\n",
    );
    for (verb, reason) in CLI_ONLY {
        let _ = writeln!(body, "- `phux {verb}`: {reason}.");
    }
}

#[cfg(test)]
mod tests {
    use super::page;
    use crate::Cli;
    use phux_mcp::tool_table::{CLI_ONLY, Surface, TOOLS};

    fn collect(meta: &usage::spec::CommandMeta<'_>, path: &str, out: &mut Vec<String>) {
        out.push(path.to_owned());
        for sub in meta.subcommands {
            let child = if path.is_empty() {
                sub.cmd.name.to_owned()
            } else {
                format!("{path} {}", sub.cmd.name)
            };
            collect(sub, &child, out);
        }
    }

    /// Every verb the table names is a real invocation path in the live
    /// usage spec (not only in the generated reference the MCP gate reads).
    #[test]
    fn every_mirrored_verb_is_in_the_live_grammar() {
        let mut paths = Vec::new();
        collect(Cli::spec().root, "", &mut paths);
        for row in TOOLS {
            if let Surface::Cli(verb) = row.surface {
                assert!(
                    paths.iter().any(|path| path == verb),
                    "{} mirrors `phux {verb}`, which the usage spec does not have",
                    row.name
                );
            }
        }
        for (verb, _) in CLI_ONLY {
            assert!(paths.iter().any(|path| path == verb), "CLI_ONLY `{verb}`");
        }
    }

    #[test]
    fn parity_page_lists_every_tool() {
        let body = page().body;
        for row in TOOLS {
            assert!(
                body.contains(&format!("| `{}` |", row.name)),
                "parity.md has no row for {}",
                row.name
            );
        }
    }
}

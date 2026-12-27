//! Alias parity, completions, and the hidden-surface guard.

use super::*;

#[test]
fn decision_entry_points_follow_the_cartridge_feature() {
    for line in [
        "phux decision",
        "phux decision list --json",
        "phux decision rpc",
    ] {
        assert_eq!(
            parse(line).is_ok(),
            cfg!(feature = "decision-inbox"),
            "{line}"
        );
    }
}

/// Parse `line` to its resolved [`Command`], panicking on any failure.
fn parsed(line: &str) -> Command {
    parse(line)
        .unwrap_or_else(|err| panic!("{line} must parse: {err}"))
        .command
        .unwrap_or_else(|| panic!("{line} names a verb"))
}

#[test]
fn aliases_parse_to_the_canonical_variants() {
    for (alias, canonical) in [
        ("phux worktree ls", "phux worktree list"),
        ("phux tag list .", "phux tag ls ."),
        ("phux plugin ls", "phux plugin list"),
        ("phux list", "phux ls"),
        ("phux theme ls", "phux theme list"),
        ("phux worktree rm feat", "phux worktree remove feat"),
        ("phux tag remove . build", "phux tag rm . build"),
        ("phux plugin rm x.y", "phux plugin remove x.y"),
        ("phux theme rm nord", "phux theme remove nord"),
        ("phux plugin log --limit 5", "phux plugin log -n 5"),
    ] {
        assert_eq!(
            format!("{:?}", parsed(alias)),
            format!("{:?}", parsed(canonical)),
            "{alias}"
        );
    }
    assert!(matches!(
        parsed("phux plugin unlink x.y"),
        Command::Plugin(crate::commands::PluginArgs {
            action: crate::commands::PluginAction::Unlink { .. }
        })
    ));
    assert!(matches!(
        parsed("phux plugin remove x.y"),
        Command::Plugin(crate::commands::PluginArgs {
            action: crate::commands::PluginAction::Remove { .. }
        })
    ));
}

/// usage-rs completion scripts are thin shells that ask the live
/// binary (`__complete_word__`). Candidates come from that request,
/// not from names baked into the script.
fn complete_line(line: &str) -> String {
    Cli::completion_request(&[
        "__complete_word__".into(),
        "--shell".into(),
        "bash".into(),
        "--line".into(),
        line.into(),
    ])
    .unwrap_or_default()
}

/// The generated completions are built from the same usage spec, so the
/// single global `--socket` declaration must still reach them.
#[test]
fn completions_still_carry_socket() {
    let answer = complete_line("phux --");
    assert!(
        answer.contains("--socket"),
        "live completions lost --socket after the root-settings rework:\n{answer}"
    );
}

/// No hidden subcommand or long flag exists outside the internal
/// allowlist, and every allowlisted entry is still hidden. No CLI spelling
/// is deprecated today, so any other hidden surface is unregistered (see
/// "Deprecating a CLI spelling" in `docs/compatibility.md`).
#[test]
fn no_unregistered_hidden_cli_surface() {
    use std::collections::BTreeSet;

    /// What only a server of phux 1.x does: each parses, so that it can say so.
    const REFUSED: &[&str] = &[
        "phux agent display",
        "phux agent doc",
        "phux agent page mirror",
        "phux agent question-receipt",
        "phux agent respond-question",
        "phux agent surface follow",
        "phux agent surface mirror",
        "phux agent surface open",
        "phux agent surface publish",
        "phux agent surface standing",
        "phux agent surface targets",
        "phux agent tree mirror",
        "phux agent tree open",
        "phux agent tree publish",
        "phux api",
        "phux credentials",
        "phux notify-mode",
        "phux organize",
        "phux pane",
        "phux perf",
        "phux process",
        "phux resource execution",
        "phux terminal",
        "phux update --close-agent-sessions",
        "phux upgrade --close-agent-sessions",
    ];
    /// Internal machine, maintainer, and compatibility commands.
    const INTERNAL: &[&str] = &[
        // The refdocs generator: machine-only since it
        // shipped.
        "phux gen-reference-docs",
        // The SSH remoting shim (`ssh HOST phux stdio-bridge`): machine
        // -invoked by `attach --host`, hidden from humans,
        // not deprecated.
        "phux stdio-bridge",
        // Far end of `phux attach --ssh`: machine-invoked
        // over ssh, same reasoning as stdio-bridge.
        "phux bootstrap",
        // `phux mcp` runs one for a target on a computer that was added.
        "phux target-pipe",
        // A plugin's `[[lua.scripts]]` event script: the server starts it
        // as a `[[startup]]` sidecar; people run `phux lua do`.
        "phux lua script",
        // The Blood desktop app runs one for each computer it shows.
        "phux lua serve",
        // An update asks the build that it installed for the last words.
        "phux update --after",
        // The Blood client asks it for the line about a newer phux.
        "phux update --notice",
        // Auto-spawn / upgrade plumbing on `phux server`.
        "phux server --daemonize",
        "phux server --seed-command",
        // The auto-spawning client's cwd for the seed pane.
        "phux server --seed-cwd",
        "phux server --resume",
        // A server from before the WebTransport removal re-execs its
        // replacement with it on a hot upgrade; parsed and ignored.
        "phux server --webtransport",
        // `phux new --empty` starts its server unseeded.
        "phux server --no-seed",
        // `phux play`'s in-pane writer half.
        "phux play --pty-writer",
        // The Claude shim's stdin JSON reader: invoked only by the
        // generated wrapper, one line of shell-safe tokens out.
        "phux agent hook-payload",
        // Its transcript reader: one `phux.transcript/v1` data object out.
        "phux agent hook-transcript",
        // Its recap writer: the finished turn's `phux.recap/v1` record.
        "phux agent hook-recap",
        // Server-bootstrapped durable ACP guardian, never a human verb.
        "phux agent host",
        // The Blood client runs it to sign with this machine's ssh-agent for
        // the panes of another one.
        "phux agent-pipe",
        // The Blood desktop app runs one for each connection to another machine.
        "phux host-pipe",
        // The bundled agent-stats hooks and previously installed copies.
        "phux agent-stats-worker",
        "phux agent stats",
        // The Claude Code and Codex `SessionStart` hook `phux skill setup` installs.
        "phux skill session-start",
        // For who comes from 1.x, whose last build names it.
        "phux preview-upgrade",
        // A creator's own words, for programs.
        "phux creator",
        // Moved to integrations/minimal; it only says so, until 0.184.0.
        "phux host minimal",
    ];

    /// Collect every hidden row of the tree under `path`: hidden long
    /// flags as `<path> --<flag>`, and each hidden subcommand as one
    /// row, its actions included.
    fn walk(meta: &usage::spec::CommandMeta<'_>, path: &str, rows: &mut BTreeSet<String>) {
        for flag in meta.flags {
            if flag.hide {
                for long in flag.flag.longs {
                    rows.insert(format!("{path} --{long}"));
                }
            }
        }
        for sub in meta.subcommands {
            let sub_path = format!("{path} {}", sub.cmd.name);
            if sub.hide {
                // A hidden verb is hidden whole, its actions with it.
                rows.insert(sub_path);
            } else {
                walk(sub, &sub_path, rows);
            }
        }
    }

    let mut tree_rows = BTreeSet::new();
    walk(Cli::spec().root, "phux", &mut tree_rows);
    for internal in INTERNAL.iter().chain(REFUSED) {
        assert!(
            tree_rows.remove(*internal),
            "{internal} is allowlisted as internal but no longer hidden \
                 in the tree; prune the allowlist"
        );
    }

    assert!(
        tree_rows.is_empty(),
        "unregistered hidden clap surface: {tree_rows:?}. Allowlist new \
         internal plumbing in INTERNAL above, or, for a deprecated \
         spelling, restore the deprecation table, its reference page, and \
         its audit from `git show d4d856229^` (see docs/compatibility.md)"
    );
}

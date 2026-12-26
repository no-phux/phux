//! The `Maintain` verbs that inspect and update this install.

use crate::commands::{JsonOpt, RemoteOpt, audit::AuditAction, report::ReportAction, update};
use usage::Args;

/// Report the running server: pid, uptime, clients
///
/// Whether a server is running and as which pid, since when, its protocol
/// version, attached clients, sessions, and where its logs live. Does not
/// start a server: with none running it says so and exits non-zero
/// (`--json` then prints `{"running": false, ...}`).
#[derive(Debug, Args)]
#[usage(
    example = "phux status",
    example = "phux status --json",
    after_help = "See also: `phux ls` lists the sessions the server holds."
)]
pub(crate) struct StatusArgs {
    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Download and install a phux release
#[derive(Debug, Args)]
#[usage(
    about = "Download and install a phux release",
    long_about = "Download and install a phux release\n\n\
            Updates phux on the selected channel, and on `blood` the Phux Blood app \
            that was installed with it. No other desktop app is touched. \
            Downloads the release archive for this platform, verifies its \
            published checksum, replaces the binaries atomically, and asks a \
            running server to re-exec so live panes survive. Use `phux version` \
            to compare the client and running server. Their protocol majors \
            must match; their package versions can differ.\n\n\
            phux updates only installs it maintains: a release archive unpacked into \
            $PHUX_INSTALL_DIR, ~/.local/bin, ~/bin, /usr/local/bin, or /opt/phux/bin. \
            For a Homebrew, Cargo, or Nix install it prints the native command \
            instead. `--rollback` puts the previous binaries back.",
    example = "phux update --check",
    example = "phux update",
    example = "phux update --channel next",
    example = "phux update --rollback",
    after_help = "See also: `phux upgrade` hands the running server to a binary that is already installed."
)]
pub(crate) struct UpdateArgs {
    /// Update options.
    #[usage(flatten)]
    pub(crate) opts: update::UpdateOpts,
}

/// Show or switch the release channel.
#[derive(Debug, Args)]
#[usage(
    about = "Show or switch the release channel",
    long_about = "Show or switch the release channel\n\n\
            Bare `phux channel` reports the rail this install follows and what \
            is published there. `phux channel next` follows green `main`; \
            `phux channel blood` the same phux on the Blood terminal engine and \
            terminal UI; \
            `phux channel latest` (also `stable`) the numbered releases. \
            Switching persists the choice and updates as `phux update \
            --channel` does.",
    example = "phux channel",
    example = "phux channel next"
)]
pub(crate) struct ChannelArgs {
    /// Channel to follow. Omit to report the current rail without changing it.
    #[usage(value_enum, value_name = "CHANNEL")]
    pub(crate) channel: Option<update::channel::ChannelArg>,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Switch the running server to the installed binary
///
/// Asks the server to snapshot every pane, re-exec the on-disk binary, and
/// take its running panes back. Clients briefly disconnect and reconnect.
/// Use `phux update` to download and install a new release. A refusal the
/// server marks as a passing race is retried for about five seconds.
#[derive(Debug, Args)]
#[usage(
    example = "phux upgrade",
    example = "phux upgrade --close-agent-sessions",
    after_help = "See also: `phux update` downloads a new release and upgrades the server for you."
)]
pub(crate) struct UpgradeArgs {
    /// Upgrade every server of yours that runs from this installation: those
    /// of phux 1.x and 2.0, and of each profile. One on a socket elsewhere is
    /// found only when `--socket` names it.
    #[usage(long)]
    pub(crate) all: bool,

    /// When an older server refuses because agent sessions exist, close
    /// them and retry without asking. Panes and agent processes keep
    /// running.
    #[usage(long)]
    pub(crate) close_agent_sessions: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Diagnose the install: config, socket, server
///
/// Runs the existing checks and reports one verdict. Read-only. Exits 1 if
/// any check failed; warnings alone exit 0. "What works here" then lists
/// each capability with its reason and fix (`checklist` in `--json`);
/// `--remote HOST` asks that machine's server for its list instead.
#[derive(Debug, Args)]
#[usage(
    example = "phux doctor",
    example = "phux doctor --json",
    example = "phux doctor --reboot",
    example = "phux doctor --remote mini"
)]
pub(crate) struct DoctorArgs {
    /// Check automatic recovery of live and waiting local panes. Read-only;
    /// exits 1 if anything needs attention. Does not reboot the machine.
    #[usage(long, conflicts("--remote"))]
    pub(crate) reboot: bool,

    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,

    /// Show another machine's "What works here" instead, as its server
    /// reports it, with each fix as a command to run from here.
    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Show where the logs live, or tail one
///
/// Bare `phux logs` prints the inventory: the server log, the per-pid
/// client logs, and the state dir, with existence, size, and age.
/// `--server` tails the server log and `--client` the newest client log.
/// `--json` prints the inventory only; it cannot combine with a tail.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent CLI flag per bool, as the verb declares them"
)]
#[derive(Debug, Args)]
#[usage(
    example = "phux logs",
    example = "phux logs --server -f",
    example = "phux logs --client -n 50"
)]
pub(crate) struct LogsArgs {
    /// Tail the canonical server log.
    #[usage(long, group = "which")]
    pub(crate) server: bool,

    /// Tail the newest per-pid client log (or the one `--pid` names).
    #[usage(long, group = "which")]
    pub(crate) client: bool,

    /// With --client: the client pid whose log to tail, instead of the
    /// newest.
    #[usage(long, value_name = "PID", requires("--client"))]
    pub(crate) pid: Option<u32>,

    /// Follow the tailed log as it grows (needs --server or --client).
    #[usage(short, long)]
    pub(crate) follow: bool,

    /// How many trailing lines to show; 200 when omitted (needs
    /// --server or --client).
    #[usage(short = 'n', long, value_name = "NUM")]
    pub(crate) lines: Option<u32>,

    /// Print JSON instead of text (`phux help json`).
    #[usage(
        long,
        conflicts("--server", "--client", "--pid", "--follow", "--lines")
    )]
    pub(crate) json: bool,
}

/// Capture or list local bug reports
///
/// Bare `phux report` lists bundles, newest first. `phux report show [ID]`
/// prints one `report.md`. `phux report new` writes a logs-and-version
/// bundle; the TUI action `report-bug` (`C-a B`) also includes the live
/// session, pane, and screen.
#[derive(Debug, Args)]
#[usage(
    example = "phux report",
    example = "phux report new \"attach hangs after sleep\"",
    example = "phux report show"
)]
pub(crate) struct ReportArgs {
    #[usage(subcommand)]
    pub(crate) action: Option<ReportAction>,
    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Read and verify this host's signed audit log
///
/// The server appends one signed, hash-chained record per security-relevant
/// event to `audit/audit.jsonl` in the state directory. `tail` prints the
/// newest records; `verify` checks the chain and every signature. Both
/// work with no server running.
#[derive(Debug, Args)]
#[usage(example = "phux audit tail", example = "phux audit verify")]
pub(crate) struct AuditArgs {
    #[usage(subcommand)]
    pub(crate) action: AuditAction,
}

/// Show what moving to phux 2.0 would do with your things
///
/// Changes nothing. It reads the sessions, tabs and panes a phux 1.x keeps
/// here, from private copies it removes again, and says what would become of
/// each. A running server is not asked and not touched. Exits 0 when there is
/// nothing to look at, 10 when there is, and 1 when nothing can be said.
#[cfg(feature = "line2")]
#[derive(Debug, Args)]
#[usage(
    example = "phux preview-upgrade",
    example = "phux preview-upgrade --json"
)]
pub(crate) struct PreviewUpgradeArgs {
    /// Look at this snapshot of a store instead
    #[usage(long, value_name = "SNAPSHOT")]
    pub(crate) from: Option<std::path::PathBuf>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

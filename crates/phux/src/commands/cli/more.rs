//! The `More` verbs, and the hidden plumbing ones.

use crate::commands::{CompletionShell, JsonOpt, RemoteOpt, perf::PerfAction};
use usage::{Args, Subcommands};

/// Inspect this binary's protocol and capabilities
#[derive(Debug, Args)]
#[usage(example = "phux runtime-info", example = "phux runtime-info --json")]
pub(crate) struct RuntimeInfoArgs {
    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Report who this connection is to the server
///
/// Prints the principal and credential id, the auth route, the peer uid,
/// the OS user and host the server runs as (also the user every pane runs
/// as), and the server's version. With `--remote HOST` it reports what
/// that dial authenticated as there. Does not start a server.
#[derive(Debug, Args)]
#[usage(example = "phux whoami", example = "phux whoami --remote mini")]
pub(crate) struct WhoamiArgs {
    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Show this client's and the server's versions
///
/// Prints the package and protocol versions of this `phux` and of the
/// server it reaches (`--remote HOST`: that host's). Without a server it
/// prints the client's lines and exits 1. Does not start a server.
#[derive(Debug, Args)]
#[usage(
    example = "phux version",
    example = "phux version --json",
    example = "phux version --remote mini"
)]
pub(crate) struct VersionArgs {
    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Print the phux(1) manual page
///
/// Writes the manual page as roff on stdout, rendered from this build's
/// help text.
#[derive(Debug, Args)]
#[usage(
    example = "phux man | man -l -",
    example = "phux man > ~/.local/share/man/man1/phux.1"
)]
pub(crate) struct ManArgs {}

/// Show the server's performance telemetry
///
/// Prints the server's always-on latency histograms, throughput counters,
/// and process figures as a table grouped by pipeline stage. Without
/// `--watch` the numbers cover the server's lifetime. Does not start a
/// server. `phux perf trace` records a span trace for Perfetto; `phux perf
/// alloc on|off` switches heap accounting.
#[derive(Debug, Args)]
#[usage(
    example = "phux perf",
    example = "phux perf --watch 1",
    example = "phux perf --json"
)]
pub(crate) struct PerfArgs {
    #[usage(subcommand)]
    pub(crate) action: Option<PerfAction>,
    #[usage(flatten)]
    pub(crate) json: JsonOpt,
    /// Poll this often and print each interval as a delta. A bare number
    /// is seconds.
    #[usage(long, value_name = "DURATION")]
    pub(crate) watch: Option<crate::commands::duration::DurationArg>,
    /// Zero the server's metrics after each snapshot.
    #[usage(long)]
    pub(crate) reset: bool,
}

/// Export sessions to an archive file, or import one
///
/// `export` writes the running server's sessions, split trees,
/// directories, and resumable agent sessions as JSON. `import` recreates
/// an archive's missing sessions, persistent and with their panes as
/// dormant records, without starting any process.
#[derive(Debug, Args)]
#[usage(
    example = "phux archive export -o sessions.json",
    example = "phux archive import --plan sessions.json",
    example = "phux archive import sessions.json",
    after_help = "See also: `phux mission archive` archives a task, not sessions."
)]
pub(crate) struct ArchiveArgs {
    #[usage(subcommand)]
    pub(crate) action: ArchiveAction,
}

/// Open a one-attach QUIC listener on this host and print how to reach it.
///
/// The far end of `phux attach --ssh`: starts the server if none is
/// running, asks it for a listener that admits only a token minted for
/// it, and prints one JSON line naming the port, the certificate
/// fingerprint to pin, and the token.
#[derive(Debug, Args)]
pub(crate) struct BootstrapArgs {
    /// The version of the phux that asked, named in a mismatch report.
    #[usage(long, value_name = "VERSION")]
    pub(crate) client_version: Option<String>,

    /// Inclusive UDP port range to bind from, e.g. `60000-61000`.
    #[usage(long, value_name = "MIN-MAX")]
    pub(crate) port_range: Option<String>,

    /// How long the listener stays open with nobody connected; `0` asks
    /// for the server default. A bare number is seconds.
    #[usage(long, value_name = "DURATION", default = "0")]
    pub(crate) linger: crate::commands::duration::DurationArg<
        crate::commands::duration::Secs,
        0,
        4_294_967_295_000,
    >,
}

/// Print a shell completion script on stdout, or install it.
#[derive(Debug, Args)]
#[usage(
    about = "Print or install a shell completion script",
    long_about = "Print or install a shell completion script\n\n\
            Prints the script on stdout, or with `--install` writes it where \
            the shell looks. \
            The script asks this binary for candidates on every Tab, so it \
            does not go stale after an upgrade. Nothing here contacts a \
            server or reads config. `--install` never edits a startup file: \
            when the shell needs a line added once, it is printed. A script \
            written by hand for zsh goes in a directory on `$fpath`.",
    example = "phux completion zsh --install",
    example = "phux completion zsh > ~/.zfunc/_phux",
    example = "phux completion fish > ~/.config/fish/completions/phux.fish"
)]
pub(crate) struct CompletionArgs {
    /// Shell dialect to generate for.
    #[usage(value_enum, value_name = "SHELL")]
    pub(crate) shell: CompletionShell,

    /// Write the script where the shell looks for it instead of printing it.
    #[usage(long)]
    pub(crate) install: bool,

    /// With `--install`, replace a file phux did not generate. No backup
    /// is kept.
    #[usage(long, requires("--install"))]
    pub(crate) force: bool,
}

/// Run the bundled MCP stdio adapter
///
/// This is a transparent launcher for the separate MCP companion
/// binary. All arguments are forwarded unchanged. With no arguments it
/// serves MCP over stdin/stdout; discovery modes include `--skill`,
/// `--schema`, `--help`, and `--version`.
#[derive(Debug, Args)]
#[usage(example = "phux mcp")]
pub(crate) struct McpArgs {
    /// Arguments forwarded unchanged to the MCP companion.
    #[usage(value_name = "ARGS", trailing_var_arg, allow_hyphen_values)]
    pub(crate) args: Vec<std::ffi::OsString>,
}

/// Print the agent skill this binary ships with, on stdout.
#[derive(Debug, Args)]
#[usage(
    about = "Print the agent skill this binary ships with",
    long_about = "Print the agent skill this binary ships with\n\n\
            Prints it on stdout. \
            The text is compiled into the executable, so it describes the verbs \
            and flags this build has. It contacts no server and reads no \
            config.\n\n\
            Scopes are `quick` (core loop and safety), `agent` (lifecycle and \
            identity), `terminal` (screen and input mechanics), and `full` \
            (everything, the default).\n\n\
            `phux skill setup` installs a small `phux` skill in each installed \
            agent's skill directory that points the agent here, plus Claude \
            Code and Codex session hooks; `status` reports them and `remove` \
            takes them out.",
    example = "phux skill",
    example = "phux skill agent",
    example = "phux skill quick | pbcopy",
    example = "phux skill setup --dry-run"
)]
pub(crate) struct SkillArgs {
    #[usage(subcommand)]
    pub(crate) action: Option<SkillAction>,

    /// Amount and subject of guidance to print.
    #[usage(value_enum, default = "full", value_name = "SCOPE")]
    pub(crate) scope: crate::skill::SkillScope,
}

/// `phux skill <action>`: install, inspect, or remove the agent skill stub.
#[derive(Debug, Subcommands)]
pub(crate) enum SkillAction {
    /// Teach every installed agent about phux
    ///
    /// Writes a stub skill named `phux` into each detected agent's user
    /// skill directory (`~/.claude/skills`, and the shared
    /// `~/.agents/skills`) that tells the agent to run `phux skill`. For
    /// Claude Code it also merges one `SessionStart` hook into
    /// `~/.claude/settings.json`, and for Codex into `~/.codex/hooks.json`
    /// (or `$CODEX_HOME/hooks.json`; Codex asks for `/hooks` approval). A
    /// `phux` skill phux did not install is left alone and reported as a
    /// conflict.
    Setup {
        /// Only this agent (repeatable). Default: every detected agent.
        #[usage(long, value_enum, value_name = "AGENT")]
        agent: Vec<crate::skill::setup::SkillAgent>,
        /// Install into this repository (`.claude/skills`, `.agents/skills`,
        /// `.claude/settings.json`, `.codex/hooks.json`) instead of the home
        /// directory.
        #[usage(long)]
        project: bool,
        /// Report what would change and change nothing.
        #[usage(long)]
        dry_run: bool,
        /// Write the stub over a `phux` skill phux did not install, or
        /// beside a `using-phux` one.
        #[usage(long)]
        force: bool,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Report each agent's skill stub and hook without changing anything
    Status {
        /// Only this agent (repeatable). Default: all four.
        #[usage(long, value_enum, value_name = "AGENT")]
        agent: Vec<crate::skill::setup::SkillAgent>,
        /// Report the repository's skills instead of the home directory's.
        #[usage(long)]
        project: bool,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Remove the skill stubs and hooks `phux skill setup` installed
    ///
    /// Only files carrying phux's stub marker and the hooks phux added are
    /// removed; any other skill or hook is left alone.
    Remove {
        /// Only this agent (repeatable). Default: all four.
        #[usage(long, value_enum, value_name = "AGENT")]
        agent: Vec<crate::skill::setup::SkillAgent>,
        /// Remove from this repository instead of the home directory.
        #[usage(long)]
        project: bool,
        /// Report what would change and change nothing.
        #[usage(long)]
        dry_run: bool,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    // Hidden: the Claude Code and Codex `SessionStart` hook `setup` installs.
    #[usage(name = "session-start", hide)]
    SessionStart {},
}

/// Regenerate the repository's generated reference pages (internal).
///
/// Hidden developer tooling behind `just docs-gen`: renders the reference
/// pages from this binary's own inventories into the checkout.
#[derive(Debug, Args)]
pub(crate) struct GenReferenceDocsArgs {
    /// Directory to write the pages into. Defaults to the checkout's
    /// generated-reference tree; run from the repository root.
    #[usage(long, value_name = "DIR")]
    pub(crate) out: Option<std::path::PathBuf>,
}

/// `phux archive <action>` — the session archive.
#[derive(Debug, Subcommands)]
pub(crate) enum ArchiveAction {
    /// Write the running server's sessions as a JSON archive
    Export {
        /// Write the archive to a path instead of stdout.
        #[usage(long, short = 'o', value_name = "PATH")]
        output: Option<std::path::PathBuf>,
    },

    /// Recreate an archive's missing sessions without starting them
    ///
    /// Each missing session becomes a persistent session and each archived
    /// local pane a dormant record; nothing is launched until `phux
    /// restore`. A session of the same name on the server is skipped.
    Import {
        /// JSON archive path, or '-' to read from stdin.
        archive: std::path::PathBuf,
        /// Print the archive's session, host, and directory organization
        /// and do not dial a server.
        #[usage(long)]
        plan: bool,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

// Its help is declared on the `Command::AgentPipe` variant.
#[derive(Debug, Args)]
pub(crate) struct AgentPipeArgs {
    /// The machine whose panes ask, as its `[[remote]]` entry names it.
    #[usage(value_name = "NAME")]
    pub(crate) host: String,
}

// Its help is declared on the `Command::HostPipe` variant.
#[derive(Debug, Args)]
pub(crate) struct HostPipeArgs {
    /// The machine, as its `[[remote]]` entry names it.
    #[usage(value_name = "NAME")]
    pub(crate) host: String,
    /// Where the client listens. Without it ssh may ask here for what the machine wants.
    #[usage(value_name = "SOCKET")]
    pub(crate) socket: Option<std::path::PathBuf>,
}

// Its help is declared on the `Command::TargetPipe` variant.
#[derive(Debug, Args)]
pub(crate) struct TargetPipeArgs {
    /// The targets are only read, so a name may be one of the added computer.
    #[usage(long)]
    pub(crate) reads: bool,

    /// Targets on one computer, such as `HOST/@7`.
    #[usage(value_name = "TARGET", required = true)]
    pub(crate) targets: Vec<String>,
}

// `phux stdio-bridge` takes no arguments; its help is declared on the
// `Command::StdioBridge` variant.
#[derive(Debug, Args)]
pub(crate) struct StdioBridgeArgs {}

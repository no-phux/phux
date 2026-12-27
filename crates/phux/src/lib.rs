//! phux CLI — subcommand parsing and dispatch, exposed as [`run`].
//!
//! A library so `src/main.rs` stays a thin shim over it.

#![forbid(unsafe_code)]
#![allow(
    clippy::print_stderr,
    reason = "binary entry point; stderr is the report"
)]
// No crate-level `clippy::print_stdout` allow: stdout goes through
// `outln!` / `out!`, which survive a closed reader (`phux ls | head`).

// usage 7's derive output names the package, even when Cargo calls it `usage`.
extern crate usage as usage_rs;

use std::ffi::OsStr;
use std::process::ExitCode;

use commands::Command;
use dispatch::dispatch;
#[cfg(test)]
pub(crate) use help::help_topic;
pub(crate) use help::render_help_page;
use help::{SHORT_HELP, help_request, rewrite_help_verb, short_help_requested_in};
use parse_error::{report_parse_error, workload_argv_carries_key_material};
use refusals::{emit_usage_error, usage_refusal};

// First, so `outln!` is in scope for every module below.
#[macro_use]
mod output;

mod actions;
mod argv;
mod capabilities;
mod commands;
mod dispatch;
mod environment;
mod exit_codes;
mod help;
mod human;
mod parse_error;
mod parse_hints;
mod refdocs;
mod refusals;
mod skill;

#[cfg(test)]
mod help_inventory;

/// The environment variable an auto-spawned daemon reads its idle backstop
/// from, so the integration harness can arm it by name rather than by a
/// literal of its own (see `AutoSpawnedServer::IDLE_BACKSTOP`).
pub use commands::server::AUTO_SPAWN_IDLE_ENV;
pub use commands::server::ENSURE_TIMEOUT_ENV;
pub use commands::server::programs;

/// Record this build's source checkout `distros/` directory, searched last
/// for a bundled `--distro`. The binary passes it so no checkout path keys
/// this library in a content-addressed build cache.
pub fn set_checkout_distros(dir: &'static str) {
    let _ = commands::config::CHECKOUT_DISTROS.set(std::path::Path::new(dir));
}

/// phux — a libghostty-backed terminal multiplexer and control plane.
#[derive(Debug, usage::Cli)]
#[usage(
    bin = "phux",
    version = env!("CARGO_PKG_VERSION"),
    unknown_flags = "error",
    completion,
    // `--rec` and `--remote` belong to the naked attach; their scope is a
    // post-parse check because globals parse on either side of a verb.
    about = "A terminal multiplexer whose server you can drive from code.",
    // The root page is laid out for 80 columns whatever the terminal is:
    // the groups read as one table, and the width test on it is exact.
    term_width = 80,
    // `phux help ...` is answered before the parser runs (see `help_request`).
    disable_help_subcommand,
    // The renderer prints its default command group first, under this
    // title, so the first group of the inventory is declared as the
    // default rather than leaving an empty `Commands:` heading above it.
    subcommand_help_heading = "Sessions"
)]
struct Cli {
    /// Recording options for the naked `phux` attach. `phux attach` carries
    /// its own copy; every other verb is pointed at `phux rec`.
    #[usage(flatten)]
    rec: commands::RecOpts,

    /// Server socket (default: `$PHUX_SOCKET`)
    // Global: `phux --socket X ls` == `phux ls --socket X`.
    // Verbs that never dial refuse it (`commands::socketless_verb`).
    #[usage(long, global, value_name = "PATH")]
    socket: Option<std::path::PathBuf>,

    /// Colour: auto (default), always, never
    // Read from argv by `output::color_enabled`, so usage errors honour it.
    // Text, not an enum: a choices list would put a second line under this
    // row in the one-line-per-flag global block. `usage_refusal` checks it.
    #[usage(long, global, value_name = "WHEN")]
    color: Option<String>,

    /// Print agent guidance and exit
    #[usage(
        long,
        value_enum,
        num_args = 0..=1,
        default_missing = "full",
        exclusive,
        value_name = "SCOPE"
    )]
    skill: Option<skill::SkillScope>,

    // The naked attach's copy; verbs that take `--remote` carry their own.
    #[usage(flatten)]
    root_remote: RootRemote,

    /// Print machine-readable capabilities (with --json)
    #[usage(long)]
    capabilities: bool,

    /// Subcommand. Defaults to attaching to the last session if omitted.
    #[usage(subcommand)]
    command: Option<Command>,
}

/// The naked attach's `--remote`, in a group of its own: a completer is
/// handed its command's half-parsed arguments, which the root has none of.
#[derive(Debug, usage::Args)]
struct RootRemote {
    /// Attach to a phux server on another machine
    #[usage(long, value_name = "HOST", complete = commands::completers::hosts)]
    remote: Option<String>,
}

/// Print the one-line build banner to stderr. Only the human-watched
/// foreground entry points (`phux server`, `phux relay run`) print it:
/// attach paths would wipe it with the alt screen, and one-shot verbs keep
/// stderr clean for scripts.
pub(crate) fn print_banner() {
    // Stable foreground build banner, not a diagnostic.
    eprintln!("{}", banner());
}

/// The banner line: `phux <version>`, nothing else.
pub(crate) fn banner() -> String {
    format!("phux {}", phux_config::build_name::label())
}

/// Whether this invocation enters the TUI (raw mode + alt screen) and must
/// keep logs off stderr: `attach`, `host attach`, naked `phux`, `new` without
/// `--json`, `worktree new|open --attach`, and `project open` without `--json`.
const fn is_interactive_client(cli: &Cli) -> bool {
    match &cli.command {
        Some(
            Command::Attach(..)
            | Command::Host(commands::HostArgs {
                action: commands::host::HostAction::Attach { .. },
            })
            | Command::Worktree(commands::WorktreeArgs {
                action:
                    commands::WorktreeAction::New { attach: true, .. }
                    | commands::WorktreeAction::Open { attach: true, .. },
            }),
        )
        | None => true,
        Some(
            Command::New(commands::NewArgs { json, .. })
            | Command::Project(commands::ProjectArgs {
                action: commands::ProjectAction::Open { json, .. },
            }),
        ) => !*json,
        _ => false,
    }
}

pub(crate) fn json_output_requested() -> bool {
    // usage-rs treats attached values as the same presence flag, even false
    // or an empty value. Match that grammar before parser/preflight errors.
    argv::argv()
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| {
            let bytes = arg.as_encoded_bytes();
            bytes == b"--json" || bytes.starts_with(b"--json=")
        })
}

/// `phux mcp`. In a pane of a 1.x server the tools are those of its program.
fn serve_tools(args: &[std::ffi::OsString]) -> ExitCode {
    let tools = Command::Mcp(commands::McpArgs {
        args: args.to_vec(),
    });
    commands::own_program::run(Some(&tools), None).unwrap_or_else(|| phux_mcp::run(args))
}

/// Endpoints answered straight from argv, before clap parses anything.
fn preparse_endpoint(args: &[std::ffi::OsString]) -> Option<ExitCode> {
    // Before the parser, so that every byte after `mcp` belongs to it,
    // including names that overlap root flags.
    if args.first().is_some_and(|arg| arg == "mcp") {
        return Some(serve_tools(&args[1..]));
    }
    // Hidden: a server starts a resumed OSC 7577 command under it. Every byte
    // after it belongs to the shell and the program, `--` included.
    if args.first().is_some_and(|arg| arg == "resume-then-shell") {
        return Some(commands::resume_then_shell::run(&args[1..]));
    }

    let flags = || args.iter().take_while(|arg| arg.as_os_str() != "--");
    let wants_capabilities = flags().any(|arg| arg == "--capabilities");
    let wants_json = flags().any(|arg| arg == "--json");
    if wants_capabilities && wants_json {
        if args.len() != 2 {
            return Some(emit_usage_error("--capabilities --json is a standalone endpoint and cannot be combined with other arguments".to_owned()));
        }
        return Some(capabilities::run());
    }

    if short_help_requested_in(args) {
        output::bytes(SHORT_HELP.as_bytes());
        return Some(ExitCode::SUCCESS);
    }

    help_request(args)
}

/// Install the process-global tracing subscriber before any runtime starts.
/// An interactive client logs to a file only (a stderr line would corrupt the
/// alt screen); everything else logs to stderr plus an optional `PHUX_LOG`
/// tee. Bind the returned guard for `main`'s lifetime so logs flush. Init
/// failure is non-fatal.
fn init_tracing(cli: &Cli) -> Option<phux_server::telemetry::WorkerGuard> {
    if is_interactive_client(cli) {
        // The client uses a synchronous file writer (no guard) so its trace
        // survives the `process::exit` detach path; see `init_client`.
        if let Err(err) = phux_server::telemetry::init_client() {
            // The client never logs to stderr, but a one-line init failure
            // on the cooked terminal (before alt screen) is acceptable and
            // beats a silent no-op subscriber.
            warn!("client tracing init failed (continuing): {err}");
        }
        return None;
    }

    let log_level = match &cli.command {
        Some(Command::Server(args)) => args.effective_log_level(),
        _ => None,
    };
    init_noninteractive_tracing(log_level)
}

fn init_noninteractive_tracing(
    log_level: Option<tracing::level_filters::LevelFilter>,
) -> Option<phux_server::telemetry::WorkerGuard> {
    match phux_server::telemetry::init_with_level(log_level) {
        Ok(guard) => guard,
        Err(err) => {
            if !json_output_requested() {
                warn!("tracing init failed (continuing): {err}");
            }
            None
        }
    }
}

pub fn run() -> ExitCode {
    let code = run_cli();
    // Under `--json`, a failure reported only as prose becomes the one
    // error document; see `output::machine`.
    output::finish(code);
    code
}

/// Another phux that asks this program something, and what is refused before
/// the arguments are parsed.
fn answered_before_parsing(args: &[std::ffi::OsString]) -> Option<ExitCode> {
    // A server about to hot-swap into this binary asks what kind of build it
    // is (`phux_config::instance::BuildKind`) before anything else runs.
    if std::env::var_os(phux_config::instance::PROBE_BUILD_KIND_ENV).is_some() {
        let kind = phux_config::instance::build_kind();
        output::bytes(format!("{}\n", kind.as_str()).as_bytes());
        return Some(ExitCode::SUCCESS);
    }
    if std::env::var_os(phux_config::instance::PROBE_UPGRADE_BLOB_ENV).is_some() {
        return Some(commands::server::answer_upgrade_preflight());
    }
    // A development build whose state directory resolves to production
    // (`PHUX_PROFILE=default` outside a temp sandbox) would log, record, and
    // provision into the day-to-day installation's state. Nothing runs.
    if let Err(refusal) = phux_config::production::refuse_dev_on_production_state(
        &phux_config::instance::state_dir_as_found(),
    ) {
        // The refusal carries its own remedies; `--help` would not help.
        return Some(commands::json_err::emit(
            json_output_requested(),
            &commands::json_err::CliError::new(commands::json_err::codes::USAGE_ERROR, refusal, ""),
            2,
        ));
    }
    // Key material never belongs on a `phux workload` command line, and argv is
    // echoed in too many places to scrub, so that verb is refused before parsing
    // (`docs/remote.md#who-can-connect`).
    if workload_argv_carries_key_material(args) {
        return Some(commands::json_err::emit(
            json_output_requested(),
            &commands::json_err::CliError::new(
                commands::json_err::codes::WORKLOAD,
                "the command line was refused and is not echoed, because it appears to contain key material",
                "pass certificates and CSRs on stdin or with --file, and keep private keys out of arguments entirely",
            ),
            2,
        ));
    }
    preparse_endpoint(args)
}

fn run_cli() -> ExitCode {
    let raw: Vec<std::ffi::OsString> = argv::argv().to_vec();
    if let Some(code) = answered_before_parsing(&raw[1..]) {
        return code;
    }
    let raw = rewrite_help_verb(raw);

    let refs: Vec<&OsStr> = raw.iter().map(std::ffi::OsStr::new).collect();
    if let Some(answer) = Cli::completion_request(&raw[1..]) {
        output::bytes(answer.as_bytes());
        return ExitCode::SUCCESS;
    }
    let mut cut = Vec::new();
    let parsed = Cli::parse_from_argv(&refs).or_else(|err| {
        cut = parse_error::with_what_is_refused(&refs, &err).ok_or(err)?;
        Cli::parse_from_argv(&cut)
    });
    let cli = match parsed {
        Ok(cli) => cli,
        Err(err) => {
            // 1.x may know words that are none here, for its own server.
            let asks = matches!(
                err,
                usage::Error::Help { .. } | usage::Error::Version { .. }
            );
            let answered = (!asks).then(|| commands::own_program::run_unread(&raw[1..]));
            return answered
                .flatten()
                .unwrap_or_else(|| report_parse_error(&refs[1..], err));
        }
    };

    // Clap's root args intentionally coexist with subcommands so the global
    // --socket works on either side of a verb. That also means `exclusive`
    // alone does not reject a following subcommand, so close that edge here
    // rather than silently ignoring the verb.
    if let Some(scope) = cli.skill {
        if cli.command.is_some() {
            return emit_usage_error(
                "--skill is a standalone endpoint and cannot be combined with a command".to_owned(),
            );
        }
        // Like clap's built-in --help and --version actions, this socketless
        // endpoint exits before tracing, config, or TTY setup.
        return skill::run(scope);
    }

    // Usage errors caught after clap: the `--rec` scope rule (see
    // `root_rec_before_verb`) and a `--socket` handed to a verb that never
    // dials a server. Both are refusals with the remedy named, and both use
    // clap's usage-error exit code.
    if let Some(code) = usage_refusal(&cli) {
        return code;
    }

    // After every refusal, so a usage error stays the only thing on stderr.
    environment::reserved::warn_unknown();

    if cli.root_remote.remote.is_none()
        && let Some(code) = commands::own_program::run(cli.command.as_ref(), cli.socket.as_deref())
    {
        return code;
    }

    // The launcher must be transparent: replace this process before tracing,
    // config, socket, or TTY setup can alter the MCP stdio contract.
    if let Some(Command::Mcp(commands::McpArgs { args })) = &cli.command {
        return phux_mcp::run(args);
    }

    // Runtime discovery must not open logs, load config, or contact a server.
    // In particular a caller's PHUX_LOG may be a blocking FIFO.
    if let Some(Command::RuntimeInfo(commands::RuntimeInfoArgs { json })) = &cli.command {
        return commands::runtime_info::run(json.json);
    }

    // The one-shot watchdog must precede any potentially blocking log open
    // (PHUX_LOG may name a FIFO). Ensure initializes tracing on its bounded
    // worker; its watchdog reports failures directly on stderr.
    if let Some(Command::Server(commands::ServerArgs {
        ensure: true,
        json,
        no_seed,
        ..
    })) = &cli.command
    {
        return commands::server::run_ensure(cli.socket, json.json, !no_seed);
    }

    // Refuse every alt-screen path before telemetry, dialing, server spawn,
    // filesystem mutation, or terminal-control output can happen.
    if is_interactive_client(&cli) {
        // A session name the running server does not hold is the real
        // mistake; report it before the terminal requirement.
        if let Some(Command::Attach(args)) = &cli.command
            && let Some(code) =
                commands::attach::missing_session_without_tty(args, cli.socket.as_deref())
        {
            return code;
        }
        if let Err(code) = commands::attach::interactive_tty_preflight() {
            return code;
        }
    }

    let timeout = std::env::var(environment::TIMEOUT_ENV).ok();
    let timeout = match environment::deadline_from(timeout.as_deref()) {
        Ok(timeout) => timeout,
        // A server makes none of these exchanges; a typo must not stop it.
        Err(_) if matches!(cli.command, Some(Command::Server(_))) => {
            Some(environment::DEFAULT_TIMEOUT)
        }
        Err(err) => return emit_usage_error(err),
    };
    let _log_guard: Option<phux_server::telemetry::WorkerGuard> = init_tracing(&cli);
    phux_client::attach::connection::install_deadline(timeout);

    let Cli {
        rec: root_rec,
        skill: _,
        root_remote,
        capabilities: _,
        color: _,
        socket,
        command,
    } = cli;

    dispatch(command, socket, &root_rec, root_remote.remote)
}

#[cfg(test)]
pub(crate) fn parse_cli<I, S>(args: I) -> Result<Cli, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let owned: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    let words: Vec<&OsStr> = owned.iter().map(|s| OsStr::new(s.as_str())).collect();
    Cli::parse_from_argv(&words).map_err(|err| format!("{err:?}"))
}

#[cfg(test)]
mod tests;

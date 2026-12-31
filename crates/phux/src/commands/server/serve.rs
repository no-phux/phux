//! `phux server` when the server is a 2.0 one.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use phux_client::blocks::terminal;
use phux_client_core::blocks::{OpenTab, Request};
use phux_config::machine_policy::{MachinePolicy, REMEDY};
use phux_core::block::{Op, Opaque};
use phux_core::resource::TerminalLaunch;
use phux_core::{Attrs, SessionLifetime};
use phux_protocol::v2::host::RETURNS;
use phux_protocol::v2::host::open::Opens;
use phux_resource::creator::Creator;
use phux_server::ServerEnv;
use phux_server::server::{Again, Config, Listen, Maker, Programs, Start, dir_of, until_signal};
use phux_server::transport::iroh::{IrohListen, relay_urls};

use super::run::{
    load_config, log_startup, machine_policy, prepare_process, report_shutdown, select_connectors,
};
use super::{restore, startup};
use crate::commands::ServerArgs;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::service::{SERVICE_MANAGED_ENV, listeners_on_resume};
use crate::exit_codes::EXIT_FAILURE;

/// Be the server until it is to end.
pub(super) fn run(args: &ServerArgs, socket: Option<PathBuf>) -> ExitCode {
    // A server of a service was started by nobody who reads this, and without
    // it no session is there after a reboot.
    let by_service = std::env::var_os(SERVICE_MANAGED_ENV).is_some();
    if let Err(code) = without(args, by_service || args.resume.is_some()) {
        return code;
    }
    let policy = MachinePolicy::read();
    if let Err(why) = allowed(&policy) {
        // After an upgrade its programs would be lost with it.
        if args.resume.is_none() {
            error!("server: {why}");
            hint!("{REMEDY}");
            return ExitCode::FAILURE;
        }
        tracing::warn!("{why}");
    }
    match prepared(args, socket, by_service, &policy) {
        Ok(config) => {
            info!("server: phux 2.0 (Ctrl-C to stop)");
            let socket = config.start.socket.clone();
            let ended = until_signal(config).map_err(|why| {
                let ways = socket.and_then(|socket| restore::ways_out(&why, &socket));
                ways.map_or_else(|| why.to_string(), |ways| format!("{why}. {ways}"))
            });
            report_shutdown(ended)
        }
        Err(code) => code,
    }
}

/// What the server does not do. `--hub` needs no word: it always reaches the
/// computers that are linked.
fn without(args: &ServerArgs, goes_on: bool) -> Result<(), ExitCode> {
    if args.autosave.is_none() {
        return Ok(());
    }
    if goes_on {
        tracing::warn!("phux 2.0 has no `--autosave`: it keeps its sessions itself");
        return Ok(());
    }
    error!("phux 2.0 has no `--autosave`: it keeps its sessions itself");
    hint!("start it without `--autosave`");
    Err(ExitCode::from(crate::exit_codes::EXIT_USAGE))
}

/// Whether the machine policy lets this server run. The ways in that a policy
/// turns off are left closed: see [`listens`].
fn allowed(policy: &MachinePolicy) -> Result<(), String> {
    for warning in policy.warnings() {
        tracing::warn!("{warning}");
    }
    // Nobody knows what one says that can not be trusted.
    if policy.untrusted() {
        return Err("the machine policy can not be trusted".to_owned());
    }
    let unix = policy.transport("unix", None);
    unix.map_err(|why| why.to_string())
}

/// Where computers that joined this one have their mail and claims.
fn work_store() -> Option<phux_work::Client> {
    crate::commands::store::client()
        .inspect_err(|why| tracing::error!(%why, "joined computers have no mail or claims here"))
        .ok()
}

fn prepared(
    args: &ServerArgs,
    socket: Option<PathBuf>,
    by_service: bool,
    policy: &MachinePolicy,
) -> Result<Config, ExitCode> {
    // Before anything can start a thread.
    let again = Again::of_this_process().map_err(|why| {
        error!("server: {why}");
        ExitCode::FAILURE
    })?;
    let socket = prepare_process(socket, args.daemonize, args.resume)?;
    let again = again.on(&socket);
    startup::private_state_dir();
    let mut theirs = load_config()?;
    let listen = listens(&mut theirs, args, &socket, policy).map_err(|why| {
        error!("server failed: {why}");
        ExitCode::FAILURE
    })?;
    startup::shell_integration(theirs.defaults.shell_integration);
    let no_screen = || startup::no_screen(|key| std::env::var_os(key));
    startup::browser_shim(theirs.defaults.browser_shim.unwrap_or_else(no_screen));
    startup::pane_env(&theirs.defaults.env);
    log_startup(&socket);
    say_unused();

    let engine = Arc::new(phux_terminal::TerminalEngine);
    let dir = dir_of(&socket).map_err(|why| {
        error!("server: {}: {why}", socket.display());
        ExitCode::FAILURE
    })?;
    let chats = super::chats::chats(&dir);
    let boards = crate::commands::verbs::mission_boards(&socket);
    let config = Config::of(&theirs, dir, engine);
    let start = Start {
        first: first(args, &config.settings.shell)?,
        socket: Some(socket),
        again: theirs.restore.on_start,
        login: by_service,
        alone_for: (args.exit_after_idle).map(|limit| Duration::from_secs(limit.secs_ceil())),
    };
    Ok(Config {
        programs: programs(),
        creators: creators(policy, chats, boards),
        interpreter: Some(crate::terminal_browser::TERMINAL_BROWSER),
        start,
        listen,
        uplinks: Some(machine_policy::uplink_source()),
        work_store: work_store(),
        audit_reads: policy.effective_audit_reads(theirs.audit.reads),
        again: Some(again),
        ..config
    })
}

/// Name the settings that this server does nothing with, once.
fn say_unused() {
    let Ok(keys) = phux_config::unused::set_now() else {
        return;
    };
    if !keys.is_empty() {
        tracing::warn!(
            "config.toml sets what the server does nothing with: {}. `phux config check` says \
             what to do instead",
            keys.join(", ")
        );
    }
}

/// The creators that are part of the server. An administrator can say that
/// nothing is shared from here.
fn creators(
    policy: &MachinePolicy,
    chats: Arc<dyn Creator>,
    boards: Arc<dyn Creator>,
) -> Vec<Arc<dyn Creator>> {
    let mut all = vec![chats, boards];
    match policy.share() {
        Ok(()) => all.push(Arc::new(phux_share::Shares::default())),
        Err(why) => tracing::info!("nothing is shared: {why}"),
    }
    all
}

/// The creators that phux is itself, whatever plugins there are, and what it is
/// started with for that.
fn programs() -> Programs {
    [document(), window()].into_iter().flatten().collect()
}

fn own(name: &str, does: &str) -> Option<Maker> {
    let command = ["phux", "creator", does].map(Into::into);
    Some(Maker::new(name.parse().ok()?, command.into()))
}

fn document() -> Option<Maker> {
    let mut maker = own(phux_document::CREATOR, "document")?;
    let flavor = phux_document::FLAVOR;
    maker.opens.push(Opens {
        flavor: flavor.parse().ok()?,
        schemes: Vec::new(),
        formats: phux_document::FORMATS.map(str::to_owned).into(),
    });
    // One program had web pages and these.
    maker.was = Some(("sh.phux.page".parse().ok()?, flavor.parse().ok()?));
    Some(maker)
}

fn window() -> Option<Maker> {
    own(phux_window::CREATOR, "window")
}

/// Where others can come in, of what the administrator of this machine leaves.
fn listens(
    theirs: &mut phux_config::Config,
    args: &ServerArgs,
    socket: &Path,
    policy: &MachinePolicy,
) -> Result<Listen, String> {
    let asked = match args.resume {
        // Its service may name others than it began with.
        Some(_) => listeners_on_resume(socket, args.listen, args.quic),
        None => (args.listen, args.quic),
    };
    let ([ws, quic], relay) =
        machine_policy::apply(policy, theirs, asked.into(), args.connect.clone());
    let mut env = ServerEnv::from_process();
    machine_policy::apply_env(policy, &mut env);
    env.ws_addr = ws.or(env.ws_addr);
    env.quic_addr = quic.or(env.quic_addr);
    env.browser = theirs.browser.clone();
    let relays = match relay_urls(&theirs.iroh.relays) {
        Ok(relays) => theirs.iroh.enabled.then_some(relays),
        // What runs in it is worth more than one way to it.
        Err(why) if args.resume.is_some() => {
            error!("nobody comes in over iroh until the config is mended: {why}");
            None
        }
        Err(why) => return Err(why),
    };
    Ok(Listen {
        policy: theirs.policy,
        env,
        connectors: select_connectors(std::mem::take(&mut theirs.connector), relay.as_deref()),
        iroh: relays.map(|relays| IrohListen {
            relays,
            ..IrohListen::public()
        }),
    })
}

/// The session that is to be there, unless it is.
fn first(args: &ServerArgs, shell: &str) -> Result<Option<(Op, Vec<Opaque>)>, ExitCode> {
    if args.no_seed {
        return Ok(None);
    }
    let words = args
        .seed_command
        .iter()
        .flat_map(|text| [shell, "-c", text])
        .map(str::to_owned);
    let opening = terminal(TerminalLaunch {
        argv: words.collect(),
        cwd: args.seed_cwd.clone(),
        ..TerminalLaunch::default()
    });
    let opening = opening.map_err(|why| {
        error!("server: {why}");
        ExitCode::FAILURE
    })?;
    let name = args.session.clone();
    let tab = OpenTab::of(opening);
    let first =
        Request::ensure_session(name, SessionLifetime::Persistent, Attrs::default(), &[tab]);
    Ok(Some(first.into_parts()))
}

/// Ask the server on `socket` to end, as the system would.
pub(crate) async fn ask_to_end(socket: &Path) -> Result<(), Refusal> {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;

    let link = crate::commands::verbs::connect(socket).await?;
    let asked = link
        .server_pid()
        .and_then(|pid| kill(Pid::from_raw(pid), Signal::SIGTERM).ok());
    asked.ok_or_else(|| {
        Refusal::new(
            codes::CLI_ERROR,
            "the server can't be ended from here: its process is not known, or another user's",
            "`phux status` says which process it is",
            EXIT_FAILURE,
        )
    })
}

/// Tell the server on `socket` that it is started again after its end, so that
/// its clients wait. One that does not know this is ended all the same.
pub(super) async fn comes_back(socket: &Path) -> Option<()> {
    let mut link = crate::commands::verbs::connect(socket).await.ok()?;
    let args = serde_json::json!({});
    link.call_host(RETURNS, &args).await.ok().map(drop)
}

/// How many blocks run on the server of `socket`, and the names of its
/// sessions. `None` when it does not say.
pub(super) fn runs(socket: &Path) -> Option<(usize, Vec<String>)> {
    let runtime = crate::commands::cli_runtime().ok()?;
    let host = runtime.block_on(async {
        let mut link = crate::commands::verbs::connect(socket).await.ok()?;
        link.host().await.ok()
    })?;
    let here = host.sessions.iter().filter(|line| line.host == host.host);
    let (blocks, names): (Vec<_>, _) = here
        .map(|line| (line.blocks as usize, line.session.name.clone()))
        .unzip();
    Some((blocks.into_iter().sum(), names))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    use super::*;

    /// What it says to the policy `text`, with this test's user as root.
    fn says(text: &str) -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|why| why.to_string())?;
        let path = dir.path().join("policy.toml");
        let written = std::fs::write(&path, text).and_then(|()| {
            let mode = |mode| std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(dir.path(), mode(0o755))?;
            std::fs::set_permissions(&path, mode(0o644))?;
            path.metadata()
        });
        let owner = written.map_err(|why| why.to_string())?.uid();
        allowed(&MachinePolicy::read_from(&path, owner))
    }

    #[test]
    fn it_does_not_start_against_the_machine_policy() {
        assert_eq!(says("allow-remote = false\nallow-share = false\n"), Ok(()));
        assert_eq!(says("audit-reads = \"full\"\n"), Ok(()));
        for (text, why) in [
            (
                "[network]\ndeny-transports = [\"unix\"]\n",
                "deny-transports",
            ),
            (
                "[network]\nallow-transports = [\"ws\"]\n",
                "allow-transports",
            ),
            ("this is no policy", "trusted"),
        ] {
            let said = says(text).expect_err(text);
            assert!(said.contains(why), "{text}: {said}");
        }
    }

    /// The address that the service names in the test after this.
    const NAMED: &str = "127.0.0.1:18788";

    /// Where a server that resumes comes in, with its service armed and the
    /// machine policy `text`. This process has a home of its own.
    fn resumed_under(text: &str) -> Result<(Listen, phux_config::Config), String> {
        let line = crate::parse_cli(["phux", "server", "--resume", "9"])?;
        let Some(crate::commands::Command::Server(args)) = line.command else {
            return Err("no server".to_owned());
        };
        let policy = crate::commands::policy::policy_from(text).map_err(|why| why.to_string())?;
        let mut theirs = phux_config::Config::default();
        theirs.policy.mode = Some(phux_config::PolicyMode::Paired);
        let socket = phux_config::socket::profile_socket_path();
        listens(&mut theirs, &args, &socket, &policy).map(|listen| (listen, theirs))
    }

    /// Arm a service that names [`NAMED`], as `phux service install --adopt`.
    fn arm(home: &Path) -> std::io::Result<()> {
        let (unit, body) = if cfg!(target_os = "macos") {
            (
                "Library/LaunchAgents/com.phux.server.plist",
                format!("<key>PHUX_QUIC_ADDR</key>\n<string>{NAMED}</string>\n"),
            )
        } else {
            (
                ".config/systemd/user/phux.service",
                format!("[Service]\nEnvironment=\"PHUX_QUIC_ADDR={NAMED}\"\n"),
            )
        };
        let state = phux_config::instance::state_dir();
        assert!(state.starts_with(home), "{}", state.display());
        for (path, text) in [
            (home.join(unit), body),
            (state.join("service-adopt-pending"), String::new()),
        ] {
            std::fs::create_dir_all(path.parent().unwrap_or(home))?;
            std::fs::write(path, text)?;
        }
        Ok(())
    }

    /// It runs itself once more, as the service and the state are found by the
    /// variables of the process.
    #[test]
    fn one_that_resumes_opens_nothing_against_the_machine_policy()
    -> Result<(), Box<dyn std::error::Error>> {
        const HOME: &str = "TEST_RESUMES_IN";
        let Some(home) = std::env::var_os(HOME).map(PathBuf::from) else {
            let home = tempfile::tempdir()?;
            let own = std::thread::current();
            let again = std::process::Command::new(std::env::current_exe()?)
                .args(["--exact", own.name().ok_or("no name")?])
                .env_clear()
                .env(HOME, home.path())
                .env("HOME", home.path())
                .env("XDG_RUNTIME_DIR", home.path().join("run"))
                .env("PHUX_PROFILE", "default")
                .output()?;
            let said = String::from_utf8_lossy(&again.stdout);
            assert!(
                again.status.success() && said.contains("1 passed"),
                "{again:?}"
            );
            return Ok(());
        };
        arm(&home)?;

        let (open, theirs) = resumed_under("")?;
        assert_eq!(
            open.env.quic_addr,
            NAMED.parse().ok(),
            "its service is read"
        );
        assert_eq!(theirs.policy.mode, Some(phux_config::PolicyMode::Paired));

        let (locked, _) = resumed_under("allow-remote = false\n")?;
        assert_eq!((locked.env.ws_addr, locked.env.quic_addr), (None, None));
        assert_eq!(locked.policy.mode, Some(phux_config::PolicyMode::Local));
        assert!(locked.iroh.is_none());
        Ok(())
    }
}

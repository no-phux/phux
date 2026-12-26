//! Local attach entry points and lookup-only diagnostics.
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::{AttachEnd, AttachError, Dial};
use phux_client::selector::{Selector, nearest};
use phux_config::socket::default_socket_path;
use phux_protocol::wire::frame::AttachTarget;

use super::home::LocalTarget;
use super::{
    attach_with_reconnect, finalize_recording, interactive_tty_preflight, nested_attach_guard,
    report_attach_end,
};
use crate::commands::json_err::{Refusal, codes};
use crate::commands::rec::RecordSpec;
use crate::commands::remote as host_registry;
use crate::commands::server::{EnsureDisposition, ensure_server};
use crate::commands::{parse_target, print_attach_error, resolve_target};

/// `phux attach [NAME]` without recording.
pub(crate) fn run_attach(session: Option<String>, socket: Option<PathBuf>) -> ExitCode {
    run_attach_rec(session, socket, None, None)
}

/// Report a configured session that could not be ensured, and whether its
/// creation may already have committed.
fn report_configured_session_failure(name: &str, err: &AttachError) {
    error!("could not prepare configured session '{name}': {err}");
    if matches!(err, AttachError::CommittedSelectionUnavailable { .. }) {
        hint!("The session operation committed. Recover its exact key; do not create it again.");
    } else {
        hint!("Inspect `phux ls` before retrying; an uncertain ensure may have committed.");
    }
}

/// Run the attach loop on a current-thread runtime and map the result to an
/// exit code, auto-spawning `phux server` first if nothing accepts (see
/// [`ensure_server`]).
pub(crate) fn run_attach_rec(
    session: Option<String>,
    socket: Option<PathBuf>,
    rec: Option<&RecordSpec>,
    config: Option<super::AttachConfig>,
) -> ExitCode {
    if let Err(code) = interactive_tty_preflight() {
        return code;
    }

    // A registered host name wins over a local session of the same name, unless
    // `--socket` says local; it goes through the same repair ladder as `--remote`.
    if socket.is_none()
        && let Some(name) = session.as_deref()
        && super::far::linked(name).is_some()
        && let Some(code) = super::remote::run_attach_two(name, None, rec)
    {
        return code;
    }
    if socket.is_none()
        && let Some(name) = session.as_deref()
        && let Some(entry) = host_registry::find(name)
    {
        return crate::commands::remote_target::run_registered(name, entry, rec);
    }

    let socket_path = socket.unwrap_or_else(default_socket_path);
    // phux-iwuc: fail before auto-spawn with the sockaddr_un limit named,
    // instead of the 2s spawn timeout + a doomed connect.
    if let Err(code) = crate::commands::ensure_socket_path_fits(&socket_path) {
        return code;
    }
    if let Err(code) = nested_attach_guard(&socket_path) {
        return code;
    }
    let session = match session
        .map(|text| {
            crate::commands::cli_runtime()?
                .block_on(session_of_target(&socket_path, &text))
                .map_err(|refusal| refusal.emit(false))
        })
        .transpose()
    {
        Ok(session) => session,
        Err(code) => return code,
    };
    let config = config.unwrap_or_else(phux_config::loader::load);
    attach_local(&socket_path, session, rec, config)
}

fn attach_local(
    socket_path: &Path,
    session: Option<String>,
    rec: Option<&RecordSpec>,
    config: super::AttachConfig,
) -> ExitCode {
    let dial = Dial::uds(socket_path);
    let looks = phux_tui::attach::attach_role().is_viewer();
    let mut intent = LocalTarget::resolve(session, config.ok().map(|cfg| cfg.defaults));
    if looks {
        intent = intent.without_beginning();
    }
    let started = if looks {
        Ok(EnsureDisposition::Reused)
    } else if let LocalTarget::Last { name, command, .. } = &intent {
        ensure_server(socket_path, name, command.as_deref(), false)
    } else {
        crate::commands::server::ensure_server_unseeded(socket_path, false)
    };
    let startup = started.as_ref().ok().copied();
    if let Err(err) = started {
        warn!("auto-spawn skipped ({err}). Start a server manually with `phux server`.");
    }

    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };

    let session_name = intent.name().to_owned();
    let explicit = matches!(intent, LocalTarget::Explicit(_));
    let (first, target, default) = match intent {
        LocalTarget::Explicit(name) => (None, AttachTarget::ByName(name), None),
        LocalTarget::Last { retry, .. } => (
            None,
            AttachTarget::Last,
            retry.then_some(session_name.as_str()),
        ),
        LocalTarget::Configured(home) => match rt.block_on(home.ensure_target(&dial, startup)) {
            Ok((connection, target)) => (Some(Box::new(connection)), target, None),
            Err(err) => {
                report_configured_session_failure(&session_name, &err);
                return ExitCode::FAILURE;
            }
        },
    };
    let result = rt.block_on(attach_with_reconnect(&dial, first, target, default, rec));
    finalize_recording(rec);
    let exit = report_local_result(result, &rt, socket_path, &session_name, explicit);
    // An idle blocking stdin read cannot be cancelled after transport loss.
    rt.shutdown_timeout(Duration::ZERO);
    exit
}

fn report_local_result(
    result: Result<AttachEnd, AttachError>,
    rt: &tokio::runtime::Runtime,
    socket_path: &Path,
    name: &str,
    explicit: bool,
) -> ExitCode {
    match result {
        Ok(end) => {
            report_attach_end(end);
            ExitCode::SUCCESS
        }
        // Already reported by the reconnect window (distinct SocketGone /
        // TimedOut lines naming `phux doctor`) — see `attach_with_reconnect`.
        Err(AttachError::Disconnected) => ExitCode::FAILURE,
        // Attach never creates: a name the live server does not hold names
        // the verb that does, instead of only relaying the refusal.
        Err(AttachError::Refused(_) | AttachError::NoSession(_))
            if explicit
                && let Ok(view) = rt.block_on(phux_client::state::get_state(socket_path))
                && session_is_missing(view.snapshot(), name) =>
        {
            let lines = missing_session_lines(view.snapshot(), name);
            crate::output::error_block(lines.iter().map(String::as_str));
            ExitCode::FAILURE
        }
        Err(err) => {
            // `phux-roz` (5): produce actionable text per variant. The
            // guard (if any) has already dropped, so this lands on the
            // cooked terminal.
            print_attach_error(&err, socket_path, name);
            ExitCode::FAILURE
        }
    }
}

/// Whether `snapshot` (a complete `GET_STATE`: session lists never
/// aggregate satellites) holds no session named `name`.
pub(super) fn session_is_missing(
    snapshot: &phux_protocol::wire::info::SessionSnapshot,
    name: &str,
) -> bool {
    snapshot.sessions.iter().all(|session| session.name != name)
}

/// The refusal for `phux attach NAME` when the server has no `NAME`: attach
/// is lookup-only, so the remedy is the verb that creates one.
pub(super) fn missing_session_lines(
    snapshot: &phux_protocol::wire::info::SessionSnapshot,
    name: &str,
) -> Vec<String> {
    let names: Vec<&str> = snapshot.sessions.iter().map(|s| s.name.as_str()).collect();
    let near = nearest(name, &names);
    let near = near
        .first()
        .map_or_default(|near| format!("; nearest: {near}"));
    vec![
        format!(
            "no session named {} on this server{near}",
            crate::output::quoted(name)
        ),
        format!(
            "create it with `phux new {}`, or run `phux ls` to list sessions",
            crate::commands::ssh_bootstrap::shell_quote(name)
        ),
    ]
}

/// The session that `text` names: by its name, or the one that holds the pane
/// or tab.
pub(crate) async fn session_of_target(socket: &Path, text: &str) -> Result<String, Refusal> {
    let selector = parse_target(Some(text))?;
    if let Selector::Session(name) = selector {
        return Ok(name);
    }
    #[cfg(feature = "line2")]
    if let Some(name) = crate::commands::two::session_of(text, socket).await? {
        return Ok(name);
    }
    let pane = resolve_target(socket, &selector, "attach").await?;
    let view = phux_client::state::get_state(socket)
        .await
        .map_err(|err| Refusal::no_server(&err, socket, "attach"))?;
    phux_client::spawn::session_name_for_terminal(view.snapshot(), &pane).ok_or_else(|| {
        Refusal::new(
            codes::NO_SUCH_TARGET,
            format!("the session of {pane} is not on this server"),
            format!("read the pane with `phux snapshot {pane}`, or attach on its own computer"),
            crate::exit_codes::EXIT_FAILURE,
        )
    })
}

/// How long the pre-terminal lookup waits for a local server to answer
/// before leaving the verdict to the terminal check.
const MISSING_SESSION_PROBE: Duration = Duration::from_secs(2);

/// `phux attach NAME` without a terminal: when a local server already runs
/// and holds no `NAME`, that is the mistake to report, ahead of the terminal
/// requirement (attach never creates). Never starts a server; any other
/// answer, a remote transport, or a registered host name leaves the
/// decision to the usual path. `None` with a terminal.
pub(crate) fn missing_session_without_tty(
    args: &crate::commands::AttachArgs,
    socket: Option<&std::path::Path>,
) -> Option<ExitCode> {
    use std::io::IsTerminal as _;
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        return None;
    }
    let name = args.session.as_deref()?;
    let remote = args.quic.is_some() || args.ws.is_some() || args.ssh.is_some();
    if remote || args.remote.is_some() {
        return None;
    }
    let socket_path = socket.map_or_else(default_socket_path, std::path::Path::to_path_buf);
    if socket.is_none()
        && (host_registry::find(name).is_some()
            || super::far::linked(name).is_some()
            || crate::commands::attach::far::split(name, &socket_path)
                .map_or(true, |found| found.is_some()))
    {
        return None;
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let name = match rt.block_on(session_of_target(&socket_path, name)) {
        Ok(name) => name,
        Err(refusal) => return Some(refusal.emit(false)),
    };
    let name = name.as_str();
    let view = rt
        .block_on(async {
            tokio::time::timeout(
                MISSING_SESSION_PROBE,
                phux_client::state::get_state(&socket_path),
            )
            .await
        })
        .ok()?
        .ok()?;
    if !session_is_missing(view.snapshot(), name) {
        return None;
    }
    let lines = missing_session_lines(view.snapshot(), name);
    crate::output::error_block(lines.iter().map(String::as_str));
    Some(ExitCode::FAILURE)
}

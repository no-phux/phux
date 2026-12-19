//! `phux upgrade` and the client-side upgrade driver `phux update` shares.
//!
//! The driver owns what a refusal means: a transient one (the tree moved, the
//! aggregate deadline passed) is asked again on a short bounded backoff; a
//! server that predates agent-session-safe handoff (phux-twft, fixed in
//! d50f8979) refuses while any `AgentSession` exists, so the driver can close
//! those sessions with consent and ask once more; anything else is final.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_config::socket::default_socket_path;
use phux_protocol::ids::ResourceId;

use crate::commands::server_target::ServerTarget;
use crate::commands::{cli_runtime, report_no_server, warn_interleaved_degradation};
use crate::output::Severity;

/// What a server said when asked to graceful-upgrade.
///
/// Re-exported from [`phux_client::upgrade`] (the wire round trip) so `phux
/// update` can drive the same primitive after it has put a new binary on
/// disk, without duplicating the "a disconnect right after the ack is
/// success" subtlety. `phux upgrade` remains the low-level verb: it re-execs
/// whatever is already on disk and discovers, downloads, and verifies
/// nothing.
pub(crate) use phux_client::upgrade::UpgradeAck;

/// The pauses between attempts after a transient refusal: four attempts
/// spread over five seconds, long enough for an exit watcher to reap a pane
/// or a tree edit to settle, short enough to stay an interactive command.
pub(crate) const TRANSIENT_BACKOFF: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_millis(1500),
    Duration::from_millis(3000),
];

/// Server refusals that ask the caller to try again: `TreeChanged` and
/// `PaneExiting` say so, and `HandoffDeadline` is the same race measured by
/// the clock.
const TRANSIENT_MARKERS: [&str; 2] = [
    "retry the upgrade",
    "did not complete within the aggregate deadline",
];

/// The refusal a server older than d50f8979 gives while it holds any
/// `AgentSession`: it asked every resource for a PTY handoff, and agent
/// sessions are built with a closed upgrade mailbox. Current servers skip a
/// closed mailbox, so no current refusal carries this text.
const LEGACY_AGENT_SESSION_MARKER: &str =
    "did not provide an upgrade handoff: actor mailbox closed";

/// What a refusal permits the driver to do about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefusalClass {
    /// A race the server expects to clear; asking again shortly succeeds.
    Transient,
    /// An older server that cannot hand off while agent sessions exist.
    LegacyAgentSessions,
    /// Asking again cannot help until something else changes.
    Fatal,
}

/// Classify a server's refusal message.
pub(crate) fn classify(message: &str) -> RefusalClass {
    if TRANSIENT_MARKERS
        .iter()
        .any(|marker| message.contains(marker))
    {
        RefusalClass::Transient
    } else if message.contains(LEGACY_AGENT_SESSION_MARKER) {
        RefusalClass::LegacyAgentSessions
    } else {
        RefusalClass::Fatal
    }
}

/// How far the driver may go when an older server refuses because of agent
/// sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Consent {
    /// `--close-agent-sessions`: close them and retry without asking.
    Granted,
    /// A terminal is attached: explain and ask.
    Ask,
    /// No one to ask: explain and print the exact commands.
    Advise,
}

impl Consent {
    /// The consent this process has: the flag wins, then a terminal on both
    /// stdin and stderr, else advice only.
    pub(crate) fn detect(close_agent_sessions: bool) -> Self {
        if close_agent_sessions {
            Self::Granted
        } else if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
            Self::Ask
        } else {
            Self::Advise
        }
    }
}

/// The server and the person the driver talks to, behind one seam so the
/// policy is tested without a socket, a clock, or a terminal.
pub(crate) trait UpgradeEnv {
    /// Send one `UPGRADE` and classify the reply.
    fn send_upgrade(&mut self) -> Result<UpgradeAck, AttachError>;
    /// The server's local `AgentSession` resources.
    fn agent_sessions(&mut self) -> Result<Vec<ResourceId>, AttachError>;
    /// Close one `AgentSession`.
    fn close_agent_session(&mut self, session: &ResourceId) -> Result<(), String>;
    /// Wait out one backoff step.
    fn sleep(&mut self, delay: Duration);
    /// Tell the person one line (stderr); silent for machine output.
    fn say(&mut self, severity: Severity, line: &str);
    /// Give an actionable remedy; silent for machine output.
    fn hint(&mut self, line: &str);
    /// Ask a yes/no question; `true` only on an explicit yes.
    fn confirm(&mut self, action: &str) -> bool;
}

/// Ask for an upgrade, retrying transient refusals on [`TRANSIENT_BACKOFF`].
/// One progress line is said before the first retry; a fatal refusal or a
/// transport failure ends the attempt at once.
pub(crate) fn request_with_retry(env: &mut dyn UpgradeEnv) -> Result<UpgradeAck, AttachError> {
    let mut ack = env.send_upgrade()?;
    for (attempt, delay) in TRANSIENT_BACKOFF.iter().enumerate() {
        let UpgradeAck::Refused(message) = &ack else {
            return Ok(ack);
        };
        if classify(message) != RefusalClass::Transient {
            return Ok(ack);
        }
        if attempt == 0 {
            let budget: Duration = TRANSIENT_BACKOFF.iter().sum();
            env.say(
                Severity::Info,
                &format!(
                    "server not ready to hand off ({message}); retrying for up to {}s",
                    budget.as_secs()
                ),
            );
        }
        env.sleep(*delay);
        ack = env.send_upgrade()?;
    }
    Ok(ack)
}

/// The whole client-side upgrade: [`request_with_retry`], then, when an older
/// server refuses because of agent sessions, close them under `consent` and
/// ask once more.
pub(crate) fn drive(
    env: &mut dyn UpgradeEnv,
    consent: Consent,
    socket: Option<&Path>,
) -> Result<UpgradeAck, AttachError> {
    let ack = request_with_retry(env)?;
    let UpgradeAck::Refused(message) = &ack else {
        return Ok(ack);
    };
    if classify(message) != RefusalClass::LegacyAgentSessions {
        return Ok(ack);
    }

    let sessions = match env.agent_sessions() {
        Ok(sessions) => sessions,
        Err(err) => {
            env.say(
                Severity::Warn,
                &format!("could not list the server's agent sessions: {err}"),
            );
            return Ok(ack);
        }
    };
    if sessions.is_empty() {
        env.say(Severity::Warn, UNLISTED_BLOCKER);
        return Ok(ack);
    }

    let ids = sessions
        .iter()
        .map(phux_client::selector::format_terminal_id)
        .collect::<Vec<_>>();
    if consent != Consent::Granted {
        env.say(
            Severity::Warn,
            &format!(
                "this server predates agent-session-safe handoff and cannot upgrade while agent \
             sessions exist ({})",
                ids.join(" ")
            ),
        );
        env.say(Severity::Info, CLOSE_EFFECT);
    }
    let proceed = match consent {
        Consent::Granted => true,
        Consent::Ask => env.confirm(&format!(
            "close {} agent session{} and retry the upgrade",
            ids.len(),
            if ids.len() == 1 { "" } else { "s" }
        )),
        Consent::Advise => {
            for line in close_commands(&ids, socket) {
                env.hint(&line);
            }
            false
        }
    };
    if !proceed {
        return Ok(ack);
    }

    for (session, id) in sessions.iter().zip(&ids) {
        match env.close_agent_session(session) {
            Ok(()) => env.say(Severity::Ok, &format!("closed agent session {id}")),
            Err(err) => env.say(
                Severity::Warn,
                &format!("could not close agent session {id}: {err}"),
            ),
        }
    }
    let retried = request_with_retry(env)?;
    if let UpgradeAck::Refused(message) = &retried
        && classify(message) == RefusalClass::LegacyAgentSessions
    {
        env.say(Severity::Warn, STILL_BLOCKED);
    }
    Ok(retried)
}

/// What closing an agent session does to the pane and the harness behind it,
/// as the integrations implement it: every phux call they make is a one-shot
/// CLI run, an emit to a closed session is only reported, and nothing maps
/// that failure to a reopen (`integrations/runtime/src/adapter.ts`
/// `AgentSessionEmitter`; omp disables itself on any failure).
const CLOSE_EFFECT: &str = "closing them keeps every pane and agent process running; only their \
     phux event logs end, and no harness reopens one at once (pi and OpenCode do with their next \
     agent session, omp when it restarts)";

/// The legacy refusal with no listed agent session: the old server still holds
/// a resource handle whose registry entry is gone (the other half of
/// phux-twft), which no client verb can reach.
const UNLISTED_BLOCKER: &str = "this server predates agent-session-safe handoff and is holding \
     a resource it no longer lists, so no client command can clear it; only a server restart \
     (`phux kill --server`, which ends every pane) replaces it";

/// The legacy refusal again after closing every listed session.
const STILL_BLOCKED: &str = "still refused after closing the agent sessions: a harness may have \
     opened a new one, or the server is holding a resource it no longer lists; run the upgrade \
     again, and if it keeps refusing only a server restart (`phux kill --server`, which ends \
     every pane) replaces it";

/// The exact commands that close `ids` and retry, for a caller with no one to
/// ask.
fn close_commands(ids: &[String], socket: Option<&Path>) -> Vec<String> {
    let phux = socket.map_or_else(
        || "phux".to_owned(),
        |path| {
            format!(
                "phux --socket {}",
                super::ssh_bootstrap::shell_quote(&path.to_string_lossy())
            )
        },
    );
    let mut lines = vec![
        "to close them and retry, run:".to_owned(),
        format!("  {phux} upgrade --close-agent-sessions"),
        "or, one at a time:".to_owned(),
    ];
    lines.extend(
        ids.iter()
            .map(|id| format!("  {phux} agent session close {id}")),
    );
    lines.push(format!("  {phux} upgrade"));
    lines
}

/// The live [`UpgradeEnv`]: one local server, one runtime, stderr, and the
/// terminal.
pub(crate) struct LiveUpgrade<'a> {
    socket: &'a Path,
    runtime: tokio::runtime::Runtime,
    quiet: bool,
}

impl<'a> LiveUpgrade<'a> {
    /// A driver environment for the server at `socket`. `quiet` keeps stderr
    /// clean for machine output.
    pub(crate) fn new(socket: &'a Path, quiet: bool) -> Result<Self, AttachError> {
        let runtime = cli_runtime().map_err(|_| {
            AttachError::Io(std::io::Error::other(
                "could not build a tokio runtime for the upgrade request",
            ))
        })?;
        Ok(Self {
            socket,
            runtime,
            quiet,
        })
    }
}

impl UpgradeEnv for LiveUpgrade<'_> {
    fn send_upgrade(&mut self) -> Result<UpgradeAck, AttachError> {
        let socket = self.socket;
        self.runtime.block_on(async move {
            let mut conn = ServerTarget::local(socket).connect().await?;
            match phux_client::upgrade::upgrade(&mut conn, 0).await {
                // The pre-exec ack. A `Disconnected` immediately after is the
                // expected blink as the old image is replaced — both mean the
                // upgrade is under way.
                Ok((ack, degradation)) => {
                    warn_interleaved_degradation(&degradation);
                    Ok(ack)
                }
                Err(AttachError::Disconnected) => Ok(UpgradeAck::Upgrading),
                Err(err) => Err(err),
            }
        })
    }

    fn agent_sessions(&mut self) -> Result<Vec<ResourceId>, AttachError> {
        let socket = self.socket;
        self.runtime.block_on(async move {
            let mut conn = ServerTarget::local(socket).connect().await?;
            let (snapshot, _degradation) = phux_client::state::get_state_on(&mut conn)
                .await?
                .into_parts();
            Ok(snapshot
                .resources
                .iter()
                .filter(|info| {
                    phux_client::resource::is_agent_session(info)
                        && matches!(info.id, ResourceId::Local { .. })
                })
                .map(|info| info.id.clone())
                .collect())
        })
    }

    fn close_agent_session(&mut self, session: &ResourceId) -> Result<(), String> {
        let socket = self.socket;
        self.runtime.block_on(async move {
            let mut conn = ServerTarget::local(socket)
                .connect()
                .await
                .map_err(|err| err.to_string())?;
            phux_client::agent_session::close(&mut conn, session)
                .await
                .map_err(|err| err.to_string())
        })
    }

    fn sleep(&mut self, delay: Duration) {
        std::thread::sleep(delay);
    }

    fn say(&mut self, severity: Severity, line: &str) {
        if !self.quiet {
            crate::output::diagnostic(severity, format_args!("{line}"));
        }
    }

    fn hint(&mut self, line: &str) {
        if !self.quiet {
            hint!("{line}");
        }
    }

    fn confirm(&mut self, action: &str) -> bool {
        !self.quiet && super::confirm::confirmed(false, action).is_ok()
    }
}

/// Ask the server at `socket_path` to graceful-upgrade in place, once, with
/// no retry: the attach-time skew reconciliation stays best-effort.
pub(crate) fn request_upgrade(socket_path: &Path) -> Result<UpgradeAck, AttachError> {
    LiveUpgrade::new(socket_path, true)?.send_upgrade()
}

/// The socket to dial, and the explicit `--socket` (if any) that printed
/// commands must repeat to reach the same server.
pub(crate) fn resolve_socket(socket: Option<PathBuf>) -> (PathBuf, Option<PathBuf>) {
    (socket.clone().unwrap_or_else(default_socket_path), socket)
}

/// `phux upgrade` — ask the running server to graceful-upgrade itself in place.
///
/// The server snapshots every pane, re-execs the on-disk binary, and re-adopts
/// the live PTYs, so the shells / editors / agents in every session survive
/// the binary update. Attached clients (including this one's siblings) see a
/// brief disconnect and reconnect. Transient refusals are retried briefly;
/// an older server blocked by agent sessions gets them closed with consent.
/// Exit codes: 0 on a clean ack or the expected re-exec disconnect, 1 on no
/// server, 2 on a server-side refusal.
///
/// This verb does not fetch anything. `phux update` is the user-facing command
/// that discovers, downloads, verifies, and installs a release and then calls
/// this one.
pub(crate) fn run_upgrade(
    socket: Option<PathBuf>,
    close_agent_sessions: bool,
    json: bool,
) -> ExitCode {
    let (socket_path, explicit) = resolve_socket(socket);
    // Machine output never prompts; the flag still grants the recovery.
    let consent = if json && !close_agent_sessions {
        Consent::Advise
    } else {
        Consent::detect(close_agent_sessions)
    };
    let outcome = LiveUpgrade::new(&socket_path, json)
        .and_then(|mut env| drive(&mut env, consent, explicit.as_deref()));

    match outcome {
        Ok(UpgradeAck::Upgrading) if json => crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "result": "upgrading",
            "socket": socket_path.display().to_string(),
        })),
        Ok(UpgradeAck::Upgrading) => {
            // Says what happened: this verb fetches nothing, so the version
            // changes only if a newer binary was already installed.
            ok!("server restarting on the binary installed on disk; sessions preserved");
            hint!("nothing was downloaded; `phux update` installs a newer release");
            ExitCode::SUCCESS
        }
        Ok(UpgradeAck::Refused(message)) => {
            error!("upgrade refused: {message}");
            ExitCode::from(2)
        }
        Ok(UpgradeAck::Unexpected(message)) => {
            error!("{message}");
            ExitCode::from(2)
        }
        Err(err) => report_no_server(&err, &socket_path, "upgrade"),
    }
}

#[cfg(test)]
mod tests;

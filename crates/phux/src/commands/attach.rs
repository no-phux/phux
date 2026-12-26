use std::cell::RefCell;
use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;

use phux_client::attach::connection::Connection;
use phux_client::attach::{AttachEnd, AttachError, Dial, InputReplayJournal};
use phux_protocol::wire::frame::AttachTarget;
use phux_tui::attach::{self, record::SessionRecorder, status_bar::Notice};

use crate::commands::rec::RecordSpec;

/// A live `--rec` recorder, shared so a graceful-upgrade reconnect continues
/// the same recording.
type RecorderHandle = Rc<RefCell<SessionRecorder>>;

/// The ADR-0053 acknowledged-input replay journal, shared across reconnect
/// attempts so a journaled operation is replayed under its original id. Remote
/// dials only.
type ReplayHandle = Rc<RefCell<InputReplayJournal>>;

/// Refuse interactive entry points before they can start a server, connect,
/// or let the driver write terminal-control sequences.
pub(crate) fn interactive_tty_preflight() -> Result<(), ExitCode> {
    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        return Ok(());
    }
    error!("phux needs a terminal to attach, and stdin or stdout isn't one");
    hint!(
        "from a script, create a session with `phux new -s NAME --json` and drive it with \
         `phux send-keys` and `phux snapshot`."
    );
    Err(ExitCode::FAILURE)
}

/// The override for [`nested_attach_guard`]: set non-empty to attach a TUI to
/// the server whose pane it is running in anyway.
pub(crate) const ALLOW_NESTED_ENV: &str = "PHUX_ALLOW_NESTED";

/// Refuse to attach an interactive client to the very server whose pane this
/// process is running in. That client would render itself inside itself:
/// every frame it draws is pane output it then has to draw again. A pane
/// carries `PHUX_TERMINAL_ID` and `PHUX_SOCKET` (set at spawn); attaching to
/// another server, a registered host, or a QUIC endpoint never trips this.
pub(crate) fn nested_attach_guard(socket_path: &Path) -> Result<(), ExitCode> {
    let env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if !is_nested_attach(
        socket_path,
        env("PHUX_TERMINAL_ID").is_some(),
        env("PHUX_SOCKET").as_deref().map(Path::new),
        env(ALLOW_NESTED_ENV).is_some(),
    ) {
        return Ok(());
    }
    error!(
        "refusing to attach from inside one of this server's own panes \
         (the client would draw itself inside itself)."
    );
    hint!(
        "Switch sessions with the session picker (`C-a s`), or set \
         {ALLOW_NESTED_ENV}=1 if nesting is intentional."
    );
    Err(ExitCode::from(2))
}

/// [`nested_attach_guard`]'s decision with the environment injected.
fn is_nested_attach(
    socket_path: &Path,
    in_pane: bool,
    pane_socket: Option<&Path>,
    allow_nested: bool,
) -> bool {
    if !in_pane || allow_nested {
        return false;
    }
    let Some(pane_socket) = pane_socket else {
        return false;
    };
    let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    canonical(pane_socket) == canonical(socket_path)
}

/// Explain how a successful attach ended, once the terminal is cooked again:
/// a detach says nothing, a last-pane death prints one line. Covers the paths
/// that return an [`AttachEnd`] rather than exiting inside the driver.
pub(crate) fn report_attach_end(end: AttachEnd) {
    if let Some(line) = end.explanation() {
        // AttachEnd::explanation owns a legacy phux prefix.
        info!("{}", line.strip_prefix("phux: ").unwrap_or(&line));
    }
}

/// Export the `--rec` capture and report it, once the TUI is down. Runs even
/// when the attach ended badly: the bytes up to the failure are playable.
pub(crate) fn finalize_recording(rec: Option<&RecordSpec>) {
    if let Some(spec) = rec {
        crate::commands::rec::finalize(spec);
    }
}

/// Attach with the Blood UI. `None`: this build or the person has only the Rust
/// one, and nothing has been shown.
#[cfg(feature = "blood-tui")]
pub(crate) async fn attach_in_blood(
    dial: &Dial,
    target: &AttachTarget,
    rec: Option<&RecordSpec>,
    card: impl FnOnce() -> Option<String>,
) -> Option<Result<AttachEnd, AttachError>> {
    let client = blood::chosen().await?;
    blood::attach(&client, dial, target, rec, card()).await
}

/// Start a newly created session without reconnect, recording or replay.
pub(crate) async fn run_attach_once(
    dial: &Dial,
    target: AttachTarget,
) -> Result<AttachEnd, AttachError> {
    #[cfg(feature = "blood-tui")]
    if let Some(end) = attach_in_blood(dial, &target, None, || None).await {
        return end;
    }
    attach::run_dial(dial, target, None, None, None).await
}

struct AttachAttempt<'a> {
    dial: &'a Dial,
    target: &'a AttachTarget,
    default_name: Option<&'a str>,
    recorder: Option<&'a RecorderHandle>,
    input_replay: Option<&'a ReplayHandle>,
}

impl AttachAttempt<'_> {
    async fn run(
        &self,
        connection: Option<Box<Connection>>,
        initial_notice: Option<Notice>,
    ) -> Result<AttachEnd, AttachError> {
        let Some(name) = self.default_name else {
            return self
                .start(connection, self.target.clone(), initial_notice)
                .await;
        };
        // An older server may refuse Last. Retry once by name, lookup only,
        // on a fresh dial. Protocol mismatches and transport errors propagate.
        let first = self
            .start(connection, AttachTarget::Last, initial_notice.clone())
            .await;
        let Err(AttachError::Refused(message) | AttachError::NoSession(message)) = first else {
            return first;
        };
        warn!("server could not resolve the last session ({message}); trying existing `{name}`");
        self.start(None, AttachTarget::ByName(name.to_owned()), initial_notice)
            .await
    }

    async fn start(
        &self,
        connection: Option<Box<Connection>>,
        target: AttachTarget,
        notice: Option<Notice>,
    ) -> Result<AttachEnd, AttachError> {
        let recorder = self.recorder.map(Rc::clone);
        let replay = self.input_replay.map(Rc::clone);
        match connection {
            Some(connection) => {
                Box::pin(attach::run_connection(
                    *connection,
                    self.dial,
                    target,
                    recorder,
                    notice,
                    replay,
                ))
                .await
            }
            None => {
                Box::pin(attach::run_dial(
                    self.dial, target, recorder, notice, replay,
                ))
                .await
            }
        }
    }
}

/// The client's cwd as a wire `cwd`, so a seed pane starts in the user's
/// project directory rather than the daemon's. `None` only when unreadable; the
/// server validates it and falls back to its default.
pub(crate) fn client_cwd() -> Option<String> {
    std::env::current_dir()
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
}

/// Flush the residual UTF-8 tail, backfill `duration`, and close the cast.
/// Idempotent: the clean-detach path finalizes before `process::exit`.
fn close_recorder(recorder: Option<RecorderHandle>) {
    let Some(handle) = recorder else {
        return;
    };
    if let Err(err) = handle.borrow_mut().finish_in_place() {
        tracing::warn!(error = %err, "closing the session recording failed");
    }
}

/// One config snapshot per attach; an unreadable file is not a missing one.
pub(super) type AttachConfig = Result<phux_config::Config, phux_config::ConfigError>;

#[cfg(feature = "blood-tui")]
mod blood;
mod bridge;
pub(crate) mod far;
mod goal;
mod home;
pub(crate) mod host_pipe;
mod local;
pub(crate) mod native;
mod reconnect;
pub(crate) mod remote;
mod stdio;
pub(crate) use home::{configured_seed, configured_session_name_template};
#[cfg(test)]
use local::{missing_session_lines, session_is_missing};
pub(crate) use local::{
    missing_session_without_tty, run_attach, run_attach_rec, session_of_target,
};
pub(crate) use reconnect::attach_with_reconnect;
pub(crate) use remote::{Repair, run_attach_remote, run_attach_remote_outcome};
pub(crate) use stdio::run_attach_stdio;

#[cfg(test)]
mod tests;

//! Wire primitives for `phux take` / `phux give` / `phux signal` — the
//! supervisory verbs (ADR-0033, "take the wheel + kill").
//!
//! `take` / `give` still issue a single control command after the caller
//! resolves a selector. [`deliver`] is the resolve-and-send path both
//! `phux signal` and MCP `phux_signal` call, so those surfaces cannot drift.

use std::path::Path;

use phux_protocol::ids::{IdempotencyKey, ResourceId};
use phux_protocol::wire::frame::{Command, CommandResult, InputMode, TerminalSignal};

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::selector::{self, Selector};
use crate::state::Degradation;
/// Every signal `phux_signal` accepts, by its argument name: the one table
/// the input schema, the validator and both name lookups read.
const SIGNALS: [(&str, TerminalSignal); 5] = [
    ("interrupt", TerminalSignal::Interrupt),
    ("freeze", TerminalSignal::Freeze),
    ("resume", TerminalSignal::Resume),
    ("terminate", TerminalSignal::Terminate),
    ("kill", TerminalSignal::Kill),
];

/// The accepted signal names, in schema order.
#[must_use]
pub fn signal_names() -> [&'static str; SIGNALS.len()] {
    SIGNALS.map(|(name, _)| name)
}

/// The wire signal an argument name selects, if it is one.
#[must_use]
pub fn signal_named(name: &str) -> Option<TerminalSignal> {
    SIGNALS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|&(_, signal)| signal)
}

/// Whether delivering `signal` is dangerous (ADR-0128): the catalog's
/// payload rule for `SIGNAL_TERMINAL`, so `freeze` and `resume`, the
/// reversible brake, are not.
#[must_use]
pub fn is_dangerous(signal: TerminalSignal) -> bool {
    phux_protocol::kinds::command_is_dangerous(&Command::SignalTerminal {
        terminal_id: ResourceId::local(1),
        signal,
        operation_id: None,
    })
}

/// What an `ACQUIRE_INPUT` / `RELEASE_INPUT` / `SIGNAL_TERMINAL` request
/// answered.
#[derive(Debug, Clone, PartialEq)]
pub enum LeaseOutcome {
    /// The server acknowledged the command.
    Ok,
    /// The server refused.
    Refused(String),
    /// An unexpected reply shape.
    Unexpected(CommandResult),
}

impl LeaseOutcome {
    /// Classify the `COMMAND_RESULT` answering one of this module's commands.
    #[must_use]
    pub fn from_result(result: CommandResult) -> Self {
        match result {
            CommandResult::Ok => Self::Ok,
            CommandResult::Error { message, .. } => Self::Refused(message),
            other => Self::Unexpected(other),
        }
    }
}

/// The `ACQUIRE_INPUT { Seize }` command that seizes `terminal_id`'s input
/// lease (`phux take`): preempts any current holder.
///
/// `ttl_ms` is ADR-0033's lease TTL — `0` means "held until released or the
/// connection drops"; any other value arms the server-side expiry timer and,
/// with `features_ext2.PRINCIPAL_LEASE`, makes the lease the caller's
/// principal's, outliving this connection (`phux take --ttl SECS`).
#[must_use]
pub const fn take_command(terminal_id: ResourceId, ttl_ms: u32) -> Command {
    Command::AcquireInput {
        terminal_id,
        mode: InputMode::Seize,
        ttl_ms,
    }
}

/// The `RELEASE_INPUT` command that returns `terminal_id` to open input
/// (`phux give`): idempotent on an open pane, refused while someone else
/// holds it.
#[must_use]
pub const fn give_command(terminal_id: ResourceId) -> Command {
    Command::ReleaseInput { terminal_id }
}

/// The `SIGNAL_TERMINAL` command that delivers `signal` to `terminal_id`'s
/// process group (`phux signal`).
#[must_use]
pub const fn signal_command(terminal_id: ResourceId, signal: TerminalSignal) -> Command {
    Command::SignalTerminal {
        terminal_id,
        signal,
        operation_id: None,
    }
}

/// Deliver `signal` to `terminal_id` under an idempotency key (`phux signal
/// --idempotency-key`).
///
/// A repeat with the same key answers the first result and delivers nothing
/// (`docs/protocol.md#receipts-retries-and-backpressure`).
pub async fn signal_keyed(
    conn: &mut Connection,
    request_id: u32,
    terminal_id: ResourceId,
    signal: TerminalSignal,
    operation_id: IdempotencyKey,
) -> Result<(LeaseOutcome, Degradation), AttachError> {
    let command = Command::SignalTerminal {
        terminal_id,
        signal,
        operation_id: Some(operation_id),
    };
    request_lease(conn, request_id, command).await
}

/// Send one command and classify its reply with its interleaved notices.
async fn request_lease(
    conn: &mut Connection,
    request_id: u32,
    command: Command,
) -> Result<(LeaseOutcome, Degradation), AttachError> {
    let (result, interleaved) = conn.request(request_id, command).await?.into_parts();
    Ok((
        LeaseOutcome::from_result(result),
        Degradation::from_interleaved(&interleaved),
    ))
}

/// Why [`deliver`] did not signal the target.
#[derive(Debug, thiserror::Error)]
pub enum SignalError {
    /// `%name` refused (ADR-0075).
    #[error(transparent)]
    Agent(#[from] crate::selector::AgentResolveError),
    /// The selector matched no pane.
    #[error("no such target")]
    Miss {
        /// What the snapshot could not see; empty means a genuine miss.
        degradation: Degradation,
    },
    /// A `#tag` matched several panes; the message names them.
    #[error("{0}")]
    Ambiguous(String),
    /// The pane is not a Terminal, so it has no process group to signal.
    #[error(transparent)]
    WrongKind(#[from] crate::read::WrongKind),
    /// Connect or transport failure.
    #[error(transparent)]
    Attach(#[from] AttachError),
}

/// A [`deliver`] that reached the server.
#[derive(Debug, Clone, PartialEq)]
pub struct Delivered {
    /// What `SIGNAL_TERMINAL` answered.
    pub outcome: LeaseOutcome,
    /// Interleaved notices from the signal round trip.
    pub interleaved: Vec<String>,
}

/// Resolve `selector` and deliver `signal` to the one pane it names.
///
/// An input-verb resolution, including the withdrawn `%name` guard.
/// Snapshot partial-view notices for a hit are appended to `notices`
/// before the signal is sent, or before a resource that is not a Terminal
/// is refused, which sends nothing.
pub async fn deliver(
    socket: &Path,
    selector: &Selector,
    signal: TerminalSignal,
    key: Option<IdempotencyKey>,
    notices: &mut Vec<String>,
) -> Result<Delivered, SignalError> {
    let mut conn = Connection::connect(socket).await?;
    let (snapshot, degradation) = crate::state::get_state_on(&mut conn).await?.into_parts();
    let terminal = resolve_one_for_input(&mut conn, selector, &snapshot, &degradation).await?;
    // A hit, even one refused for its kind, came from this partial view.
    notices.extend(degradation.notices().iter().cloned());
    let resolved = selector::Resolved::in_snapshot(&snapshot, terminal);
    crate::read::require_terminal(crate::read::Verb::Signal, &resolved)?;
    let terminal = resolved.id;
    let (outcome, interleaved) = match key {
        None => request_lease(&mut conn, 1, signal_command(terminal, signal)).await?,
        Some(key) => signal_keyed(&mut conn, 1, terminal, signal, key).await?,
    };
    drop(conn);
    Ok(Delivered {
        outcome,
        interleaved: interleaved.notices().to_vec(),
    })
}

/// The one pane an input verb addresses. `%name` never travels
/// [`selector::pick_target_pane`] (ADR-0075 point 3).
async fn resolve_one_for_input(
    conn: &mut Connection,
    selector: &Selector,
    snapshot: &phux_protocol::wire::info::SessionSnapshot,
    degradation: &Degradation,
) -> Result<ResourceId, SignalError> {
    if let Selector::Agent(name) = selector {
        return Ok(crate::state::resolve_agent_on(conn, name, snapshot, true)
            .await?
            .terminal);
    }
    let candidates = crate::state::resolve_targets_on(conn, selector, snapshot).await?;
    if let Some(message) = selector::ambiguous_tag(selector, &candidates, snapshot) {
        return Err(SignalError::Ambiguous(message));
    }
    selector::pick_target_pane(&candidates, &snapshot.focused_resource).ok_or_else(|| {
        SignalError::Miss {
            degradation: degradation.clone(),
        }
    })
}

/// The `phux signal --json` document, which MCP `phux_signal` also
/// returns.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct SignalDocument<'a> {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The target as given.
    pub target: &'a str,
    /// The signal's name.
    pub signal: &'a str,
    /// Always `true`: a refusal is an error.
    pub delivered: bool,
    /// Always `true`, like `delivered`.
    pub signaled: bool,
}

/// The [`SignalDocument`] for a delivered `signal`. One builder for the CLI
/// and the MCP `phux_signal` tool.
#[must_use]
pub fn signal_document(target: &str, signal: &str) -> serde_json::Value {
    serde_json::json!(SignalDocument {
        schema_version: crate::agent::document::V1,
        target,
        signal,
        delivered: true,
        signaled: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn deliver_on(
        spec: crate::testkit::ScriptSpec,
        target: &str,
    ) -> (
        Result<Delivered, SignalError>,
        Vec<String>,
        Vec<phux_protocol::wire::frame::FrameKind>,
    ) {
        let dir = tempfile::tempdir().expect("temp dir");
        let (socket, server) = crate::testkit::serve_one(dir.path(), spec);
        let selector = crate::selector::parse(target).expect("selector");
        let mut notices = Vec::new();
        let result = deliver(
            &socket,
            &selector,
            TerminalSignal::Freeze,
            None,
            &mut notices,
        )
        .await;
        (result, notices, server.await.expect("scripted server task"))
    }

    #[tokio::test]
    async fn deliver_signals_a_resolved_pane_and_warns_on_a_partial_hit() {
        use crate::testkit::ScriptSpec;
        use phux_protocol::ids::{SessionId, WindowId};
        use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

        const NOTICE: &str = "satellite build-box is unreachable: link is down";
        let session = SessionId::new(1);
        let window = WindowId::new(10);
        let snapshot = SessionSnapshot::new(session, window, ResourceId::local(1))
            .with_sessions(vec![SessionInfo::new(session, "work").with_window_count(1)])
            .with_windows(vec![WindowInfo::new(window, session, "shell")])
            .with_resources(vec![ResourceInfo::new(
                ResourceId::local(1),
                window,
                80,
                24,
            )]);

        let (result, notices, seen) =
            deliver_on(ScriptSpec::new().state(snapshot.clone()), "@1").await;
        let delivered = result.expect("signal");
        assert_eq!(delivered.outcome, LeaseOutcome::Ok);
        assert!(notices.is_empty());
        assert!(
            seen.iter().any(|frame| matches!(
                frame,
                phux_protocol::wire::frame::FrameKind::Command {
                    command: Command::SignalTerminal {
                        signal: TerminalSignal::Freeze,
                        ..
                    },
                    ..
                }
            )),
            "expected SIGNAL_TERMINAL freeze; sent {seen:?}"
        );

        let (result, notices, _) = deliver_on(
            ScriptSpec::new()
                .state(snapshot.clone())
                .degradation_notice(NOTICE),
            "@1",
        )
        .await;
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(notices, [NOTICE]);

        let (result, notices, _) = deliver_on(
            ScriptSpec::new().state(snapshot).degradation_notice(NOTICE),
            "@9",
        )
        .await;
        assert!(
            matches!(
                result,
                Err(SignalError::Miss { ref degradation }) if degradation.notices() == [NOTICE]
            ),
            "{result:?}"
        );
        assert!(notices.is_empty());
    }

    #[tokio::test]
    async fn deliver_refuses_a_document_before_signalling() {
        use crate::testkit::ScriptSpec;
        use phux_protocol::ids::{ResourceKind, SessionId, WindowId};
        use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};

        let window = WindowId::new(10);
        let snapshot = SessionSnapshot::new(SessionId::new(1), window, ResourceId::local(1))
            .with_resources(vec![
                ResourceInfo::new(ResourceId::local(2), window, 80, 24)
                    .with_kind(ResourceKind::Document),
            ]);
        let notice = "satellite build-box is unreachable: link is down";
        let spec = ScriptSpec::new().state(snapshot).degradation_notice(notice);
        let (result, notices, seen) = deliver_on(spec, "@2").await;
        let Err(SignalError::WrongKind(refusal)) = result else {
            panic!("expected a kind refusal, got {result:?}");
        };
        assert_eq!(refusal.kind, ResourceKind::Document);
        assert_eq!(notices, [notice], "the partial view is still reported");
        assert!(
            !seen.iter().any(|frame| matches!(
                frame,
                phux_protocol::wire::frame::FrameKind::Command {
                    command: Command::SignalTerminal { .. },
                    ..
                }
            )),
            "nothing is signalled: {seen:?}"
        );
    }

    /// `phux signal --json` and `phux_signal` print this one document: the
    /// CLI's `delivered` and the tool's `signaled`, side by side.
    #[test]
    fn signal_document_carries_both_surfaces_fields() {
        assert_eq!(
            signal_document("@1", "freeze"),
            serde_json::json!({
                "schema_version": 1,
                "target": "@1",
                "signal": "freeze",
                "delivered": true,
                "signaled": true,
            })
        );
    }
}

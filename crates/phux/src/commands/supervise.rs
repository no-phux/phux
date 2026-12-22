//! `phux take` / `phux give` / `phux signal` — the supervisory verbs
//! (ADR-0033, "take the wheel + kill").
//!
//! `take` / `give` resolve a selector client-side to one pane (the same
//! front door `send-keys` / `run` use) and issue a single control command
//! built by [`phux_client::signal`]. `signal` calls
//! [`phux_client::signal::deliver`], the same path MCP `phux_signal` uses.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_client::read::Verb;
use phux_client::signal::{LeaseOutcome, SignalError};
use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::wire::frame::TerminalSignal;

use crate::commands::ctx::{self, Ctx};
use crate::commands::json_err::{CliError, Refusal};
use crate::commands::{command_on, parse_target, partial, read_kind, resolve_target_for_input};
use crate::exit_codes::EXIT_USAGE;

/// Version of the `take`, `give`, and `signal` `--json` documents.
pub(crate) const SUPERVISE_SCHEMA_VERSION: u8 = 1;

/// `phux take --ttl DURATION TARGET` — seize the input lease over the
/// resolved pane so only this principal's input reaches the PTY.
/// Uses `Seize` mode, so it preempts any current holder. With a TTL the
/// lease is the caller's principal's, not this one-shot connection's
/// (`features_ext2.PRINCIPAL_LEASE`): it holds until it expires or `give`.
pub(crate) fn take(args: crate::commands::TakeArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::TakeArgs { target, ttl, json } = args;
    let ttl = u32::try_from(ttl.secs_ceil()).unwrap_or(u32::MAX);
    run_lease(&target, json.json, socket, Some(ttl_ms(ttl)))
}

/// `phux give TARGET` — release this principal's input lease over the
/// resolved pane, returning it to open input. Idempotent on an open pane;
/// refused while someone else holds it.
pub(crate) fn give(args: crate::commands::GiveArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::GiveArgs { target, json } = args;
    run_lease(&target, json.json, socket, None)
}

/// Seconds to the wire's `ttl_ms`. `--ttl` is range-checked at parse time;
/// the saturation is defense in depth.
const fn ttl_ms(ttl: u32) -> u32 {
    ttl.saturating_mul(1000)
}

/// `take` is `Some(ttl_ms)`; `give` is `None`, distinguishing the two verbs
/// for the shared resolve-then-request body below.
fn run_lease(target: &str, json: bool, socket: Option<PathBuf>, take: Option<u32>) -> ExitCode {
    let verb = if take.is_some() {
        Verb::Take
    } else {
        Verb::Give
    };
    ctx::run_local(socket, json, |ctx| {
        let selector = parse_target(Some(target))?;
        ctx.rt.block_on(async {
            let terminal_id = resolve_target_for_input(ctx.socket(), &selector, verb).await?;
            let terminal = terminal_id.local_id();
            let command = if let Some(ttl_ms) = take {
                phux_client::signal::take_command(terminal_id, ttl_ms)
            } else {
                phux_client::signal::give_command(terminal_id)
            };
            let mut conn = Connection::connect(ctx.socket())
                .await
                .map_err(|err| ctx.unreachable(&err, verb.name()))?;
            // An older server, or a hub relaying to a satellite, would release
            // the lease as this command exits.
            let held = terminal.is_some()
                && conn
                    .server_features_ext2()
                    .contains(ServerFeatureExt2::PrincipalLease);
            if take.is_some() && !held {
                return Err(Refusal::new(
                    "unsupported",
                    format!(
                        "{target} cannot be held after this command exits: its server \
                         is too old or on another machine"
                    ),
                    "upgrade that server, or hold the wheel with `phux attach --take`",
                    EXIT_USAGE,
                ));
            }
            let outcome = command_on(&mut conn, 1, command)
                .await
                .map(LeaseOutcome::from_result)
                .map_err(|err| ctx.unreachable(&err, verb.name()))?;
            check_applied(verb.name(), target, outcome)?;
            if json {
                return Ok(crate::output::json(&serde_json::json!({
                    "schema_version": SUPERVISE_SCHEMA_VERSION,
                    "terminal_id": terminal,
                    "held": take.is_some(),
                    "ttl_secs": take.map(|ms| ms / 1000),
                })));
            }
            match take {
                Some(ttl_ms) => outln!(
                    "phux: took the wheel of {target} (expires in {}s)",
                    ttl_ms / 1000
                ),
                None => outln!("phux: released the wheel of {target}"),
            }
            Ok(ExitCode::SUCCESS)
        })
    })
}

/// Refuse a lease or signal the server did not apply: `server_error` for a
/// refusal, `unexpected_reply` for an answer this client cannot read. Exit 2.
fn check_applied(verb: &str, target: &str, outcome: LeaseOutcome) -> Result<(), Refusal> {
    let err = match outcome {
        LeaseOutcome::Ok => return Ok(()),
        LeaseOutcome::Refused(message) => CliError::new(
            "server_error",
            format!("{verb} refused for {target}: {message}"),
            "run `phux resource show TARGET` to see who holds the pane",
        ),
        LeaseOutcome::Unexpected(other) => CliError::new(
            "unexpected_reply",
            format!(
                "{target}: {}",
                phux_client::explain::explain_unexpected(verb, &other)
            ),
            "upgrade the client or the server so they agree on the reply",
        ),
    };
    Err(Refusal::from_error(err, EXIT_USAGE))
}

/// `phux signal TARGET SIGNAL` — deliver a POSIX signal to the resolved pane's
/// process group. `freeze`/`resume` is the reversible brake; the
/// ending signals are dangerous and need `yes` or a typed "y",
/// asked before anything is dialed.
pub(crate) fn signal(args: crate::commands::SignalArgs, socket: Option<PathBuf>) -> ExitCode {
    let (target, signal, yes, json) = (args.target, args.signal, args.yes, args.json.json);
    let key = match crate::commands::spawn::parse_key_arg(args.idempotency_key.as_deref(), json) {
        Ok(key) => key,
        Err(code) => return code,
    };
    ctx::run_local(socket, json, |ctx| {
        let target = target.as_str();
        let selector = parse_target(Some(target))?;
        let wire_signal = TerminalSignal::from(signal);
        if phux_client::signal::is_dangerous(wire_signal) && !yes {
            ctx.rt
                .block_on(refuse_kind_before_asking(ctx.socket(), &selector))?;
            let action = format!("signal {target} ({})", signal.name());
            if let Err(code) = crate::commands::confirm::confirmed_for(json, yes, &action) {
                // Declining has already been reported.
                return Ok(code);
            }
        }
        ctx.rt.block_on(async {
            let mut notices = Vec::new();
            let result = phux_client::signal::deliver(
                ctx.socket(),
                &selector,
                wire_signal,
                key,
                &mut notices,
            )
            .await;
            for notice in &notices {
                warn!("{} saw only part of the fleet — {notice}", "signal");
            }
            let delivered = result.map_err(|err| signal_refusal(ctx, target, err))?;
            for message in delivered.interleaved {
                warn!("partial results — {message}");
            }
            check_applied("signal", target, delivered.outcome)?;
            if json {
                return Ok(crate::output::json(&phux_client::signal::signal_document(
                    target,
                    signal.name(),
                )));
            }
            outln!("phux: signalled {target} ({})", signal.name());
            Ok(ExitCode::SUCCESS)
        })
    })
}

/// A signal that never reached the server's decision. A miss keeps status
/// 1 like every single-pane verb, and still never claims absence on a
/// partial view.
fn signal_refusal(ctx: &Ctx<PathBuf>, target: &str, err: SignalError) -> Refusal {
    match err {
        SignalError::Miss { degradation } => {
            partial::target_miss_keeping_status(Some(target), &degradation)
        }
        SignalError::Agent(err) => crate::commands::agent_refusal(&err, true),
        SignalError::Ambiguous(message) => crate::commands::ambiguous_target(message),
        SignalError::WrongKind(err) => read_kind::wrong_kind_refusal(&err),
        SignalError::Attach(err) => ctx.unreachable(&err, "signal"),
    }
}

/// A dangerous signal asks first, so a target that is not a Terminal is
/// refused before the question rather than after it. Only an exact ID can
/// name another kind; anything else, or an unreachable server, is left to
/// [`phux_client::signal::deliver`] to resolve and report.
async fn refuse_kind_before_asking(
    socket: &std::path::Path,
    selector: &phux_client::selector::Selector,
) -> Result<(), Refusal> {
    let Some(id) = selector.explicit_id() else {
        return Ok(());
    };
    let Ok(view) = phux_client::state::get_state(socket).await else {
        return Ok(());
    };
    let resolved = phux_client::read::Resolved::in_snapshot(view.snapshot(), id);
    phux_client::read::require_terminal(Verb::Signal, &resolved)
        .map_err(|err| read_kind::wrong_kind_refusal(&err))
}

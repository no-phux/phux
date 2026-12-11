use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::AttachError;
use phux_client::read::Verb;
use phux_client::recovery::{EffectCertainty, NextAction, Recovery, ScopeKind};
use phux_client::send_keys::QuietSend;
use phux_protocol::ids::ResourceId;

use crate::commands::ctx::{self, Ctx};
use crate::commands::json_err::Refusal;
use crate::commands::{parse_target, resolve_targets_for_input};

/// Version of the `send-keys --json` and `paste --json` receipts.
pub(crate) const RECEIPT_SCHEMA_VERSION: u8 = 1;

/// `phux send-keys TARGET KEYS...` — send input to a pane via the
/// side-effect-free `ROUTE_INPUT` route.
pub(crate) fn run(args: crate::commands::SendKeysArgs, socket: Option<PathBuf>) -> ExitCode {
    let (target, keys, json) = (args.target, args.keys, args.json.json);
    let quiet = args.when_quiet.map(|quiet| {
        let timeout = args.timeout.map_or(
            phux_client::send_keys::DEFAULT_QUIET_TIMEOUT,
            crate::commands::duration::DurationArg::get,
        );
        (quiet.get(), timeout)
    });
    ctx::run_local(socket, json, |ctx| {
        check_send_keys(&keys).map_err(|err| key_spec_refusal(&err))?;
        let selector = parse_target(Some(&target))?;
        ctx.rt.block_on(async {
            // Keys reach a Terminal only; a document's input is typed intents.
            // A `#tag` reaches every pane that has it.
            let panes = resolve_targets_for_input(ctx.socket(), &selector, Verb::SendKeys).await?;
            let mut events = 0;
            let mut delivered = 0;
            for pane in &panes {
                let sent = match quiet {
                    Some((quiet, timeout)) => {
                        phux_client::send_keys::send_when_quiet(
                            ctx.socket(),
                            pane,
                            &keys,
                            quiet,
                            timeout,
                        )
                        .await
                    }
                    None => phux_client::send_keys::send_counted(ctx.socket(), pane, &keys)
                        .await
                        .map(QuietSend::Sent),
                };
                events = match sent.map_err(|failure| {
                    let delivered = delivered + failure.delivered;
                    input_failure(ctx, &target, "send-keys", delivered, &failure.error)
                })? {
                    QuietSend::Sent(events) => events,
                    other => return Err(not_quiet(other, pane, delivered)),
                };
                delivered += events;
            }
            Ok(report_receipt(json, &panes, events))
        })
    })
}

/// A `--when-quiet` send that wrote nothing to `pane`: the server cannot
/// hold it (exit 2), or someone kept typing until the timeout (exit 124).
/// `delivered` counts what earlier panes of a `#tag` received.
fn not_quiet(outcome: QuietSend, pane: &ResourceId, delivered: usize) -> Refusal {
    let pane = phux_client::selector::format_terminal_id(pane);
    let earlier = if delivered == 0 {
        String::new()
    } else {
        format!(" (earlier panes received {delivered} events)")
    };
    if outcome == QuietSend::ServerTooOld {
        return Refusal::new(
            crate::commands::json_err::codes::SERVER_TOO_OLD,
            format!(
                "the server cannot hold keys until {pane} is quiet; nothing was sent to it{earlier}"
            ),
            "upgrade the server, or send without --when-quiet",
            crate::exit_codes::EXIT_USAGE,
        );
    }
    Refusal::new(
        crate::commands::json_err::codes::TIMED_OUT,
        format!(
            "someone kept typing into {pane} until the timeout; nothing was sent to it{earlier}"
        ),
        "re-run later, or with a longer --timeout",
        crate::exit_codes::EXIT_WAIT_TIMEOUT,
    )
}

/// Refuse `keys` before anything is sent: a flag typed after TARGET, or an
/// argument that looks like a key but is none.
fn check_send_keys(keys: &[String]) -> Result<(), phux_client::send_keys::KeySpecError> {
    trailing_flag(keys).map_or_else(|| phux_client::send_keys::check_keys(keys), Err)
}

/// A key spelled like a long flag (`--json`, `--yes`). Flags are read only
/// before TARGET, so it would be typed into the pane: refuse it instead.
fn trailing_flag(keys: &[String]) -> Option<phux_client::send_keys::KeySpecError> {
    let (index, spec) = keys.iter().enumerate().find(|(_, key)| {
        !key.contains(char::is_whitespace)
            && key
                .strip_prefix("--")
                .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()))
    })?;
    Some(phux_client::send_keys::KeySpecError {
        index,
        spec: spec.clone(),
        reason: "it is a flag, and flags go before TARGET (`phux send-keys --json TARGET KEYS...`)"
            .to_owned(),
    })
}

/// A key argument that looks like a key name but is none: `invalid_key_spec`,
/// exit 2, nothing sent. Shared with `phux agent send-keys`.
pub(crate) fn key_spec_refusal(err: &phux_client::send_keys::KeySpecError) -> Refusal {
    Refusal::new(
        crate::commands::json_err::codes::INVALID_KEY_SPEC,
        format!(
            "key {} ('{}') is not a key: {}; nothing was sent",
            err.index.saturating_add(1),
            err.spec,
            err.reason
        ),
        "key names: Enter, Tab, BTab, Escape, Space, BSpace, Up, Down, Left, Right, Home, \
         End, PageUp (PPage), PageDown (NPage), Insert (IC), Delete (DC), F1-F24, each \
         with optional C-/M-/S- prefixes. To type the word itself, use `phux paste`",
        crate::exit_codes::EXIT_USAGE,
    )
}

/// The receipt for input the server acknowledged: `{schema_version, sent,
/// terminal_id, terminal_ids, events}` under `--json`, silence otherwise.
/// `terminal_ids` lists every pane reached (several for a `#tag`),
/// `terminal_id` the first, and `events` what each pane received.
pub(crate) fn report_receipt(json: bool, panes: &[ResourceId], events: usize) -> ExitCode {
    if !json {
        return ExitCode::SUCCESS;
    }
    crate::output::json(&serde_json::json!({
        "schema_version": RECEIPT_SCHEMA_VERSION,
        "sent": true,
        "terminal_id": panes.first().and_then(ResourceId::local_id),
        "terminal_ids": panes.iter().map(ResourceId::local_id).collect::<Vec<_>>(),
        "events": events,
    }))
}

/// A failed `ROUTE_INPUT`, exit 1. Under `--json`, the error carries what
/// reached the pane: nothing after a refusal of the first event, an unknown
/// part once any event was acknowledged.
pub(crate) fn input_failure(
    ctx: &Ctx<PathBuf>,
    target: &str,
    verb: &str,
    delivered: usize,
    err: &AttachError,
) -> Refusal {
    let refusal = ctx
        .unreachable(err, verb)
        .with_recovery(input_recovery(delivered, err));
    match err {
        AttachError::Io(_) => refusal,
        AttachError::Refused(msg) | AttachError::WrongResourceKind(msg) => {
            refusal.with_human(vec![format!(
                "{verb} refused for '{target}': {msg} (try `phux ls`)"
            )])
        }
        other => refusal.with_human(vec![format!("{verb} failed: {other}")]),
    }
}

/// What a retry of a failed send may assume. A refusal or a lost
/// connection: the server's own reason is in the message; the stable part
/// is what reached the pane.
const fn input_recovery(delivered: usize, err: &AttachError) -> Recovery {
    let (certainty, next) = if delivered == 0 && !matches!(err, AttachError::Disconnected) {
        (EffectCertainty::NotApplied, NextAction::RetryNewOperation)
    } else {
        (EffectCertainty::Unknown, NextAction::Reconcile)
    };
    Recovery::new(ScopeKind::InputServerIncarnation, None, certainty, next)
}

#[cfg(test)]
mod props;

#[cfg(test)]
mod tests {
    use super::*;

    /// What reached the pane decides the recovery: a refusal before any
    /// event is a safe retry; anything acknowledged, or a dropped
    /// connection, has to be reconciled by reading the pane.
    #[test]
    fn a_failed_send_says_what_reached_the_pane() {
        let ctx = Ctx::local(Some(PathBuf::from("/tmp/phux-test.sock")), true).unwrap();
        for (delivered, err, certainty) in [
            (
                0,
                AttachError::Refused("no".to_owned()),
                EffectCertainty::NotApplied,
            ),
            (
                1,
                AttachError::Refused("no".to_owned()),
                EffectCertainty::Unknown,
            ),
            (0, AttachError::Disconnected, EffectCertainty::Unknown),
        ] {
            let refusal = input_failure(&ctx, "@1", "send-keys", delivered, &err);
            let doc = crate::commands::json_err::error_document(&refusal.err, refusal.exit);
            assert_eq!(
                doc["error"]["recovery"]["effect_certainty"],
                serde_json::json!(certainty),
                "{delivered} {err:?}",
            );
        }
    }

    /// A flag after TARGET would be typed into the pane, so it is refused;
    /// text that merely starts with dashes is still typed.
    #[test]
    fn a_flag_after_the_keys_is_refused() {
        let keys = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        for (words, refused) in [
            (&["x", "Enter", "--json"][..], Some(2)),
            (&["--yes"], Some(0)),
            (&["x", "--socket=/tmp/s"], Some(1)),
            (&["git commit --amend", "Enter"], None),
            (&["--", "-x", "--1", "x"], None),
        ] {
            assert_eq!(
                trailing_flag(&keys(words)).map(|err| err.index),
                refused,
                "{words:?}"
            );
        }
    }
}

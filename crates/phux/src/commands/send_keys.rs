use std::process::ExitCode;

use phux_client::recovery::{EffectCertainty, NextAction, Recovery, ScopeKind};

use crate::commands::json_err::Refusal;

/// Version of the `send-keys --json` and `paste --json` receipts.
pub(crate) const RECEIPT_SCHEMA_VERSION: u8 = 1;

/// Refuse `keys` before anything is sent: a flag typed after TARGET, or an
/// argument that looks like a key but is none.
pub(crate) fn check_send_keys(keys: &[String]) -> Result<(), phux_client::send_keys::KeySpecError> {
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
        reason: format!(
            "it is a flag, and flags go before TARGET (`phux send-keys {spec} TARGET KEYS...`)"
        ),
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

/// The receipt for input the server acknowledged
/// ([`phux_client::send_keys::SentDocument`]) under `--json`, silence
/// otherwise.
pub(crate) fn report_receipt(json: bool, receipt: &impl serde::Serialize) -> ExitCode {
    if !json {
        return ExitCode::SUCCESS;
    }
    crate::output::json(receipt)
}

/// `is_safe`: nothing went in anywhere.
pub(crate) const fn retry(is_safe: bool) -> Recovery {
    let (certainty, next) = if is_safe {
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
        // The hint names the flag that was typed, not always `--json`.
        let yes = trailing_flag(&keys(&["x", "--yes"])).map(|err| err.reason);
        assert_eq!(
            yes.as_deref(),
            Some(
                "it is a flag, and flags go before TARGET (`phux send-keys --yes TARGET KEYS...`)"
            )
        );
    }
}

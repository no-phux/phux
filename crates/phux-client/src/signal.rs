//! Wire primitives for `phux take` / `phux give` / `phux signal` — the
//! supervisory verbs (ADR-0033, "take the wheel + kill").
//!
//! `take` / `give` still issue a single control command after the caller
//! resolves a selector. [`deliver`] is the resolve-and-send path both
//! `phux signal` and MCP `phux_signal` call, so those surfaces cannot drift.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, TerminalSignal};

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
pub(crate) fn signal_names() -> [&'static str; SIGNALS.len()] {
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

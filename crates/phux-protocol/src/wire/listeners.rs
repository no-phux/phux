//! Remote-listener bind outcomes, a trailing additive JSON object on
//! [`super::info::SessionSnapshot`].

use serde::{Deserialize, Serialize};

/// Bumped when the JSON shape of [`RemoteListenersReport`] changes incompatibly.
pub const REMOTE_LISTENERS_SCHEMA_VERSION: u32 = 1;

/// Why a remote listener that was expected did not bind.
///
/// `snake_case` on the wire so `phux doctor --json` and log greps stay stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ListenerDisabledReason {
    /// The credential store would not load at boot (older servers only).
    TokenStoreLoadFailed,
    /// TLS acceptor / QUIC endpoint build failed after the cert was on disk.
    TlsSetupFailed,
    /// Self-signed (or operator) certificate could not be provisioned.
    CertProvisionFailed,
    /// The socket bind itself failed (address in use, permission, etc.).
    BindFailed,
    /// Auto-overlay gate closed (`PHUX_NO_AUTO_LISTEN`, non-default profile).
    OverlayGateClosed,
    /// Auto-overlay gate was open but no overlay address was detected.
    NoOverlayAddress,
    /// The `[policy] mode` admits no remote listener (none is set, or it is
    /// `local`), so a server resumed across an upgrade left it unbound
    /// rather than exit and end its panes.
    PolicyModeRefused,
    /// A reason this build does not know, from a newer server; only that
    /// row reads it, the rest of the report stays readable.
    #[serde(other)]
    Unknown,
}

impl ListenerDisabledReason {
    /// Stable `snake_case` label for doctor hints and logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TokenStoreLoadFailed => "token_store_load_failed",
            Self::TlsSetupFailed => "tls_setup_failed",
            Self::CertProvisionFailed => "cert_provision_failed",
            Self::BindFailed => "bind_failed",
            Self::OverlayGateClosed => "overlay_gate_closed",
            Self::NoOverlayAddress => "no_overlay_address",
            Self::PolicyModeRefused => "policy_mode_refused",
            Self::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for ListenerDisabledReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which remote transport a [`RemoteListenerSlot`] describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RemoteListenerTransport {
    /// Secure WebSocket (`wss://`), including the auto-bound overlay port.
    Wss,
    /// QUIC (always TLS).
    Quic,
    /// WebTransport (HTTP/3 over QUIC). Legacy: servers since the
    /// WebTransport removal never report it; kept so an older server's
    /// report still decodes.
    Wt,
    /// An outbound `[[connector]]` tunnel to a relay: not a bound socket,
    /// so `addr` is the relay this server dials and `bound` means the tunnel
    /// is up. One row per relay. Older readers see it as `unknown`.
    Relay,
    /// The direct device-to-device iroh endpoint: `addr` is its
    /// `iroh://ENDPOINT-ID`, dialed by key rather than bound to an address.
    /// Older readers see it as `unknown`.
    Iroh,
    /// A transport this build does not know, from a newer server.
    #[serde(other)]
    Unknown,
}

impl RemoteListenerTransport {
    /// Stable `snake_case` label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wss => "wss",
            Self::Quic => "quic",
            Self::Wt => "wt",
            Self::Relay => "relay",
            Self::Iroh => "iroh",
            Self::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for RemoteListenerTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One configured or auto-bound remote listener's bind outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RemoteListenerSlot {
    /// Transport this row describes.
    pub transport: RemoteListenerTransport,
    /// Whether this process intended to bind this transport.
    pub expected: bool,
    /// Whether a listener is currently accepting.
    pub bound: bool,
    /// Bound or intended socket address, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addr: Option<String>,
    /// Why `expected && !bound`, when the server knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<ListenerDisabledReason>,
    /// Set while the server retries a bind that failed for a reason that
    /// can clear by itself (the address is not assigned yet, the port is
    /// briefly held): the last bind error. The listener goes live without
    /// a restart once it binds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
    /// Set while this bound listener's recent replies could not leave the
    /// host (a send error such as `No route to host`): how many, to which
    /// peer, and the last error. A healthy bind with no return route to a
    /// peer looks like this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_failure: Option<String>,
    /// The configured address this row stands in for, because a server of phux
    /// 1.x has it. It takes nobody in any more once that address is had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instead_of: Option<String>,
}

impl RemoteListenerSlot {
    /// A transport that was asked for and is listening.
    #[must_use]
    pub fn bound(transport: RemoteListenerTransport, addr: impl Into<String>) -> Self {
        Self {
            transport,
            expected: true,
            bound: true,
            addr: Some(addr.into()),
            disabled_reason: None,
            waiting: None,
            reply_failure: None,
            instead_of: None,
        }
    }

    /// The same row, standing in for `addr`.
    #[must_use]
    pub fn standing_in_for(mut self, addr: impl Into<String>) -> Self {
        self.instead_of = Some(addr.into());
        self
    }

    /// Why a row that stands in for another is there, for humans.
    #[must_use]
    pub fn stand_in_label(&self) -> Option<String> {
        let addr = self.instead_of.as_ref()?;
        Some(format!("for {addr} while that port is kept for phux 1.x"))
    }

    /// A transport that was asked for and did not bind.
    #[must_use]
    pub const fn disabled(
        transport: RemoteListenerTransport,
        addr: Option<String>,
        reason: ListenerDisabledReason,
    ) -> Self {
        Self {
            transport,
            expected: true,
            bound: false,
            addr,
            disabled_reason: Some(reason),
            waiting: None,
            reply_failure: None,
            instead_of: None,
        }
    }

    /// A transport whose bind failed transiently and is being retried.
    /// Older readers see it as `bind_failed`.
    #[must_use]
    pub fn waiting(
        transport: RemoteListenerTransport,
        addr: impl Into<String>,
        error: impl Into<String>,
    ) -> Self {
        Self {
            waiting: Some(error.into()),
            ..Self::disabled(
                transport,
                Some(addr.into()),
                ListenerDisabledReason::BindFailed,
            )
        }
    }

    /// An auto-bound transport whose overlay address has not appeared yet;
    /// the server keeps detecting and binds once it does. Older readers see
    /// it as `no_overlay_address`.
    #[must_use]
    pub fn waiting_for_address(transport: RemoteListenerTransport) -> Self {
        Self {
            waiting: Some("no private network address yet".to_owned()),
            ..Self::disabled(transport, None, ListenerDisabledReason::NoOverlayAddress)
        }
    }

    /// Whether this row waits for its overlay address to appear.
    #[must_use]
    pub fn is_waiting_for_address(&self) -> bool {
        self.waiting.is_some()
            && self.disabled_reason == Some(ListenerDisabledReason::NoOverlayAddress)
    }

    /// A relay tunnel this server dials and has up.
    #[must_use]
    pub fn relay_up(relay: impl Into<String>) -> Self {
        Self::bound(RemoteListenerTransport::Relay, relay)
    }

    /// A relay tunnel being dialed or redialed; `error` is the last
    /// failure, `None` before the first attempt ends.
    #[must_use]
    pub fn relay_down(relay: impl Into<String>, error: Option<String>) -> Self {
        Self {
            waiting: Some(error.unwrap_or_else(|| "connecting".to_owned())),
            ..Self::disabled(
                RemoteListenerTransport::Relay,
                Some(relay.into()),
                ListenerDisabledReason::BindFailed,
            )
        }
    }

    /// Why this row is not listening, for humans: `waiting for a private
    /// network address`, `waiting to bind (<error>)`, `redialing the relay
    /// (<error>)`, or `disabled (<reason>)`.
    #[must_use]
    pub fn unbound_label(&self) -> String {
        if self.is_waiting_for_address() {
            return "waiting for a private network address".to_owned();
        }
        match (&self.waiting, self.disabled_reason) {
            (Some(error), _) if self.transport == RemoteListenerTransport::Relay => {
                format!("redialing ({error})")
            }
            (Some(error), _) => format!("waiting to bind ({error})"),
            (None, reason) => format!(
                "disabled ({})",
                reason.map_or("unknown", ListenerDisabledReason::as_str)
            ),
        }
    }

    /// True when doctor should treat this row as a problem. One that only
    /// stands in for another is none.
    #[must_use]
    pub const fn is_unhealthy(&self) -> bool {
        self.expected && !self.bound && self.instead_of.is_none()
    }
}

/// Server-reported remote listener table on `GET_STATE` (schema v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[non_exhaustive]
pub struct RemoteListenersReport {
    /// JSON schema version; newer versions stay readable for known fields.
    pub schema_version: u32,
    /// One row per configured or auto-bound remote transport.
    pub listeners: Vec<RemoteListenerSlot>,
}

impl RemoteListenersReport {
    /// Empty report at the current schema version.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            schema_version: REMOTE_LISTENERS_SCHEMA_VERSION,
            listeners: Vec::new(),
        }
    }

    builder_setters! {
        /// Builder: replace the listener rows.
        fn with_listeners(listeners: Vec<RemoteListenerSlot>) => listeners;
    }

    /// Upsert a slot by transport (later writes win for the same transport);
    /// relay rows are keyed by transport and relay, one per connector. A row
    /// that stands in for another is kept beside it, until it is known what became of that one.
    pub fn upsert(&mut self, slot: RemoteListenerSlot) {
        let gave_up = slot.disabled_reason.is_some() && slot.waiting.is_none();
        let is_settled = slot.bound || gave_up;
        if is_settled && slot.instead_of.is_none() {
            let stands_in = |row: &RemoteListenerSlot| row.instead_of.is_some();
            self.listeners
                .retain(|row| row.transport != slot.transport || !stands_in(row));
        }
        let same = |row: &RemoteListenerSlot| {
            row.transport == slot.transport
                && row.instead_of.is_some() == slot.instead_of.is_some()
                && (slot.transport != RemoteListenerTransport::Relay || row.addr == slot.addr)
        };
        if let Some(existing) = self.listeners.iter_mut().find(|row| same(row)) {
            *existing = slot;
        } else {
            self.listeners.push(slot);
        }
    }

    /// What is open, or could not be, only because phux 1.x has a port that
    /// the person configured. For humans.
    pub fn stand_ins(&self) -> impl Iterator<Item = String> + '_ {
        self.listeners.iter().filter_map(|slot| {
            let why = slot.stand_in_label()?;
            let addr = slot.addr.as_deref().unwrap_or("?");
            let is = if slot.bound {
                "open"
            } else {
                "taken, so not open"
            };
            Some(format!("{} {addr} {is} {why}", slot.transport))
        })
    }

    /// Rows where the server expected a bind and does not have one.
    pub fn unhealthy(&self) -> impl Iterator<Item = &RemoteListenerSlot> {
        self.listeners.iter().filter(|slot| slot.is_unhealthy())
    }

    /// Serialize for the trailing `SessionSnapshot` JSON field.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            format!("{{\"schema_version\":{REMOTE_LISTENERS_SCHEMA_VERSION},\"listeners\":[]}}")
        })
    }

    /// Parse a trailing JSON field; unknown fields are ignored by serde.
    #[must_use]
    pub fn from_json(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A newer server's reason or transport folds to `Unknown` in its own
    /// row instead of dropping the whole report.
    #[test]
    fn an_unknown_reason_or_transport_reads_as_unknown_in_its_row() {
        let report = RemoteListenersReport::from_json(
            r#"{"schema_version":1,"listeners":[
                {"transport":"quic","expected":true,"bound":false,"disabled_reason":"later"},
                {"transport":"carrier_pigeon","expected":true,"bound":true,"addr":"x"},
                {"transport":"wss","expected":true,"bound":true,"addr":"y"}]}"#,
        )
        .expect("one unknown value must not drop the report");
        let rows: Vec<_> = report
            .listeners
            .iter()
            .map(|row| (row.transport, row.disabled_reason))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    RemoteListenerTransport::Quic,
                    Some(ListenerDisabledReason::Unknown)
                ),
                (RemoteListenerTransport::Unknown, None),
                (RemoteListenerTransport::Wss, None),
            ]
        );
    }

    #[test]
    fn waiting_slot_round_trips_and_reads_as_bind_failed_without_the_field() {
        let slot = RemoteListenerSlot::waiting(
            RemoteListenerTransport::Quic,
            "100.64.0.2:8788",
            "Cannot assign requested address (os error 99)",
        );
        assert!(slot.is_unhealthy());
        assert_eq!(
            slot.unbound_label(),
            "waiting to bind (Cannot assign requested address (os error 99))"
        );
        let old = RemoteListenersReport::from_json(
            r#"{"schema_version":1,"listeners":[{"transport":"quic","expected":true,"bound":false,"disabled_reason":"bind_failed"}]}"#,
        )
        .expect("parse");
        assert_eq!(old.listeners[0].unbound_label(), "disabled (bind_failed)");
    }

    #[test]
    fn a_slot_waiting_for_its_address_says_so_and_reads_as_no_overlay_address_without_the_field() {
        let slot = RemoteListenerSlot::waiting_for_address(RemoteListenerTransport::Wss);
        assert!(slot.is_unhealthy() && slot.is_waiting_for_address());
        assert_eq!(slot.addr, None);
        assert_eq!(
            slot.unbound_label(),
            "waiting for a private network address"
        );
        let old = RemoteListenersReport::from_json(
            r#"{"schema_version":1,"listeners":[{"transport":"wss","expected":true,"bound":false,"disabled_reason":"no_overlay_address"}]}"#,
        )
        .expect("parse");
        assert!(!old.listeners[0].is_waiting_for_address());
        assert_eq!(
            old.listeners[0].unbound_label(),
            "disabled (no_overlay_address)"
        );
    }

    /// Its port is closed when the search for the real one ends, however it
    /// ends.
    #[test]
    fn a_second_port_is_named_only_while_the_first_is_waited_for() {
        let quic = RemoteListenerTransport::Quic;
        let refused = ListenerDisabledReason::BindFailed;
        for ended in [
            RemoteListenerSlot::bound(quic, "a:1"),
            RemoteListenerSlot::disabled(quic, Some("a:1".into()), refused),
        ] {
            let mut report = RemoteListenersReport::new();
            report.upsert(RemoteListenerSlot::waiting(quic, "a:1", "in use"));
            report.upsert(RemoteListenerSlot::bound(quic, "a:3").standing_in_for("a:1"));
            report.upsert(RemoteListenerSlot::waiting(quic, "a:1", "no address"));
            assert_eq!(report.stand_ins().count(), 1);
            report.upsert(ended.clone());
            assert_eq!(report.listeners, [ended]);
        }
    }

    /// Each connector keeps its own relay row, replaced in place as its
    /// tunnel comes and goes, and says it is redialing while it is down.
    #[test]
    fn relay_rows_are_one_per_relay_and_say_they_redial() {
        let mut report = RemoteListenersReport::new();
        report.upsert(RemoteListenerSlot::relay_down("a.example:4433", None));
        report.upsert(RemoteListenerSlot::relay_down("b.example:4433", None));
        report.upsert(RemoteListenerSlot::relay_up("a.example:4433"));
        assert_eq!(report.listeners.len(), 2);
        assert!(report.listeners[0].bound);
        let down = RemoteListenerSlot::relay_down("b.example:4433", Some("timed out".into()));
        assert!(down.is_unhealthy());
        assert_eq!(down.unbound_label(), "redialing (timed out)");
        assert_eq!(
            RemoteListenersReport::from_json(&report.to_json()).expect("round trip"),
            report
        );
    }
}

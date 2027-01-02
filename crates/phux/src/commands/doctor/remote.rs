//! Remote listeners: whether they are bound and reachable off this host.

use std::path::PathBuf;

use phux_pairing::commands::doctor::WssOffer;

use super::{Check, cli_runtime};
use crate::commands::listening::listening;

/// Did every remote listener the running server expected actually bind? Asks
/// the server over UDS, so a fixed-on-disk store cannot hide a dead remote
/// surface.
pub(super) fn check_remote_listeners(socket_path: &std::path::Path) -> Check {
    if !socket_path.exists() {
        return Check::warn(
            "remote-listeners",
            "no server to ask about remote listeners",
            "start one with `phux server --ensure`",
        );
    }
    let Ok(rt) = cli_runtime() else {
        return Check::warn(
            "remote-listeners",
            "could not build a runtime to ask the server about remote listeners",
            "retry; if this persists it is a bug worth filing",
        );
    };
    let report = match rt.block_on(listening(socket_path)) {
        Ok(heard) => heard.report,
        Err(err) => {
            let pid = crate::commands::diagnostics::recovery_pid(&err, socket_path);
            return remote_probe_failure(socket_path, &err, pid);
        }
    };
    let token_store_ok = phux_server::auth::ReloadingTokenStore::load(
        std::env::var_os("PHUX_WS_TOKENS")
            .map_or_else(phux_server::auth::default_token_store_path, PathBuf::from),
    )
    .is_ok();
    remote_listeners_check(report.as_ref(), token_store_ok)
}

/// The hint when the remote-listener probe cannot ask the server.
pub(super) fn remote_probe_failure(
    socket_path: &std::path::Path,
    err: &phux_client::attach::AttachError,
    pid: Option<i32>,
) -> Check {
    use crate::commands::diagnostics::{
        STALE_SOCKET_HINT, SocketFailure, UNANSWERED_SOCKET_HINT, socket_failure,
    };
    let detail = format!("could not ask the server about remote listeners: {err}");
    match socket_failure(socket_path, err, pid) {
        SocketFailure::Incompatible(lines) => Check::fail(
            "remote-listeners",
            lines.first().cloned().unwrap_or_default(),
            lines.into_iter().skip(1).collect::<Vec<_>>().join("\n"),
        ),
        SocketFailure::Dead => Check::warn("remote-listeners", detail, STALE_SOCKET_HINT),
        SocketFailure::Other => Check::warn("remote-listeners", detail, UNANSWERED_SOCKET_HINT),
    }
}

/// The pure half of [`check_remote_listeners`].
pub(super) fn remote_listeners_check(
    report: Option<&phux_protocol::wire::RemoteListenersReport>,
    token_store_ok: bool,
) -> Check {
    let Some(report) = report else {
        return Check::pass(
            "remote-listeners",
            "server did not publish a remote-listener report (no remote transport configured, \
             or an older server)",
        );
    };
    if report.listeners.is_empty() {
        return Check::pass(
            "remote-listeners",
            "no remote listeners were configured or auto-bound",
        );
    }
    let unhealthy: Vec<_> = report.unhealthy().collect();
    if unhealthy.is_empty() {
        let bound = report
            .listeners
            .iter()
            .filter(|slot| slot.bound)
            .map(|slot| match (slot.transport, &slot.addr) {
                (phux_protocol::wire::RemoteListenerTransport::Relay, Some(relay)) => {
                    format!("relay {relay}")
                }
                (transport, _) => transport.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        return Check::pass("remote-listeners", format!("remote surface up: {bound}"));
    }
    let detail = unhealthy
        .iter()
        .map(|slot| {
            let at = slot
                .addr
                .as_ref()
                .map_or_else(String::new, |addr| format!(" at {addr}"));
            format!("{}{at} {}", slot.transport, slot.unbound_label())
        })
        .chain(report.stand_ins())
        .collect::<Vec<_>>()
        .join("; ");
    let headline = format!("remote surface down: {detail}");
    let hint = remote_listeners_hint(&unhealthy, token_store_ok);
    // A listener still retrying its bind heals by itself; only a given-up
    // one needs the operator.
    if unhealthy.iter().all(|slot| slot.waiting.is_some()) {
        Check::warn("remote-listeners", headline, hint)
    } else {
        Check::fail("remote-listeners", headline, hint)
    }
}

/// Are the replies of a bound listener leaving this host? A listener can be
/// bound and answer a local probe while the host has no return route to its
/// peers (a LAN route shadowing the tailnet one). `None` when the server
/// reports no failed reply.
pub(super) fn check_remote_replies(socket_path: &std::path::Path) -> Option<Check> {
    if !socket_path.exists() {
        return None;
    }
    let rt = cli_runtime().ok()?;
    let heard = rt.block_on(listening(socket_path)).ok()?;
    remote_replies_check(&heard.report?)
}

/// The pure half of [`check_remote_replies`].
pub(super) fn remote_replies_check(
    report: &phux_protocol::wire::RemoteListenersReport,
) -> Option<Check> {
    let detail = report
        .listeners
        .iter()
        .filter_map(|slot| {
            let failure = slot.reply_failure.as_ref()?;
            let at = slot
                .addr
                .as_ref()
                .map_or_else(String::new, |addr| format!(" at {addr}"));
            Some(format!("{}{at}: {failure}", slot.transport))
        })
        .collect::<Vec<_>>();
    if detail.is_empty() {
        return None;
    }
    Some(Check::warn(
        "remote-replies",
        format!(
            "listening, but replies are not leaving this host ({})",
            detail.join("; ")
        ),
        "the listener and the pairing are fine: this host has no working route back to that \
         peer. Check which route it takes (`route -n get <peer>` on macOS, `ip route get \
         <peer>` on Linux) and that the overlay's routes are installed (`tailscale status`); \
         a LAN or VPN route covering the overlay's range is the usual cause. No re-pair or \
         restart is needed",
    ))
}

/// The remedy for the listeners `unhealthy` names, most specific cause first.
pub(super) fn remote_listeners_hint(
    unhealthy: &[&phux_protocol::wire::RemoteListenerSlot],
    token_store_ok: bool,
) -> &'static str {
    use phux_protocol::wire::ListenerDisabledReason;
    let any = |reason: ListenerDisabledReason| {
        unhealthy
            .iter()
            .any(|slot| slot.disabled_reason == Some(reason))
    };
    if any(ListenerDisabledReason::PolicyModeRefused) {
        return "the server resumed across an upgrade with no [policy] mode admitting a remote \
                listener, and kept its panes by leaving them unbound: set [policy] mode = \
                \"paired\" in config.toml (or remove the listener), then `phux upgrade` so they \
                bind with panes intact";
    }
    if any(ListenerDisabledReason::TokenStoreLoadFailed) {
        return if token_store_ok {
            "the credential store loads now, but this server disabled the listeners at boot — \
             restart or `phux upgrade` so they re-bind"
        } else {
            "fix the credential store (remove a pre-versioned file and pair again), \
             then restart or `phux upgrade` the server"
        };
    }
    if unhealthy
        .iter()
        .any(|slot| slot.transport == phux_protocol::wire::RemoteListenerTransport::Relay)
    {
        return "the server redials the relay by itself: check that `phux relay run` is up and \
                reachable there, that the connector's token-file holds the token \
                `phux relay pair` printed, and that cert-fingerprint matches the relay's";
    }
    if unhealthy.iter().any(|slot| slot.waiting.is_some()) {
        return "the server retries the bind by itself and listens as soon as it succeeds: \
                bring up the network or overlay that owns the address (or free the port); \
                no restart is needed";
    }
    "check the server log for the bind error, then restart or `phux upgrade` after fixing it"
}

/// Ask the running server what it is doing with wss.
pub(super) fn server_wss_offer(socket_path: &std::path::Path) -> WssOffer {
    if !socket_path.exists() {
        return WssOffer::Absent;
    }
    let Ok(rt) = cli_runtime() else {
        return WssOffer::Absent;
    };
    let Ok(heard) = rt.block_on(listening(socket_path)) else {
        return WssOffer::Absent;
    };
    let Some(report) = heard.report else {
        return WssOffer::Absent;
    };
    let Some(slot) = report
        .listeners
        .iter()
        .find(|slot| slot.transport == phux_protocol::wire::RemoteListenerTransport::Wss)
    else {
        return WssOffer::Absent;
    };
    // A listener still waiting has nothing to probe; `remote-listeners`
    // reports the wait.
    if slot.waiting.is_some() {
        return WssOffer::Absent;
    }
    if slot.is_unhealthy() {
        return slot
            .disabled_reason
            .map_or(WssOffer::Absent, WssOffer::Disabled);
    }
    if slot.bound {
        WssOffer::Bound {
            addr: slot.addr.clone(),
        }
    } else {
        WssOffer::Absent
    }
}

#[cfg(test)]
mod tests;

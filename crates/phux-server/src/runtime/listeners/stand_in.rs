//! A second port for a 2.0 server while a server of phux 1.x has the first.
//!
//! The old one keeps the port that paired devices know for as long as its
//! programs live. A device that finds it there tries this one. It is as open as
//! the first and no more: the same address,
//! certificate, records and rights, and only where the port is held.

use std::convert::Infallible;
use std::net::SocketAddr;

use phux_protocol::wire::{ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport};
use tracing::{info, warn};

use super::remote::{build_quic_listener_for, build_ws_listener};
use super::{Home, retry};

/// How far it is from the configured port. Next to it is often the port of the
/// other transport.
const BESIDE: u16 = 2;

/// Take devices in there until this is dropped, which ends no connection. It
/// looks for no third port when that one can't be had.
pub(super) async fn serve(
    transport: RemoteListenerTransport,
    held: SocketAddr,
    home: &impl Home,
) -> Infallible {
    if let Some(port) = held.port().checked_add(BESIDE) {
        listen(transport, held, SocketAddr::new(held.ip(), port), home).await;
    }
    std::future::pending().await
}

async fn listen(
    transport: RemoteListenerTransport,
    held: SocketAddr,
    addr: SocketAddr,
    home: &impl Home,
) {
    let record = |slot: RemoteListenerSlot| home.record(slot.standing_in_for(held.to_string()));
    if let Err(error) = retry::probe_bind(transport, addr) {
        warn!(%transport, %addr, %held, %error, "phux 1.x has the port, and the one beside it can't be had");
        let reason = ListenerDisabledReason::BindFailed;
        let slot = RemoteListenerSlot::disabled(transport, Some(addr.to_string()), reason);
        return record(slot);
    }
    info!(%transport, %addr, %held, "phux 1.x has the port; listening beside it until that is free");
    let (paired, env) = (home.workload_mtls_required(), home.env());
    let ended = if transport == RemoteListenerTransport::Wss {
        let (listener, slot) = build_ws_listener(addr, paired, &env).await;
        record(slot);
        let Some(listener) = listener else { return };
        home.accept(&listener).await
    } else {
        let (listener, slot) = build_quic_listener_for(addr, paired, &env);
        record(slot);
        let Some(listener) = listener else { return };
        home.accept(&home.adopt(listener)).await
    };
    if let Err(error) = ended {
        warn!(%transport, %addr, %error, "the port beside the one of phux 1.x is closed");
    }
}

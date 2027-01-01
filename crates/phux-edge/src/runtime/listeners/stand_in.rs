//! A second port for a 2.0 server while a server of phux 1.x has the first.
//!
//! The old one keeps the port that paired devices know for as long as its
//! programs live. A device that finds it there tries this one. It is as open as
//! the first and no more: the same address,
//! certificate, records and rights, and only where the port is held.

use std::convert::Infallible;
use std::io;
use std::net::SocketAddr;

use phux_protocol::wire::{ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport};
use tracing::{info, warn};

use super::Home;
use super::remote::{build_quic_listener_for, build_ws_listener};
use super::retry::{ComesFirst, First, Retried, is_transient, probe_bind, retry_until_bindable};

/// How far it is from the configured port. Next to it is often the port of the
/// other transport.
pub(crate) const BESIDE: u16 = phux_dial::hub::BESIDE_OLD;

/// Take devices in there until this is dropped, which ends no connection. While
/// that one is held too it waits for it, and looks for no third.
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
    let waits = |error: &io::Error| {
        warn!(%transport, %addr, %held, %error, "phux 1.x has the port, and the one beside it can't be had yet");
        let (addr, why) = (addr.to_string(), error.to_string());
        record(RemoteListenerSlot::waiting(transport, addr, why));
    };
    match until_free(transport, addr, waits, home).await {
        Retried::Bindable => {}
        Retried::Cancelled => return,
        Retried::GaveUp(error) => {
            warn!(%transport, %addr, %held, %error, "phux 1.x has the port, and the one beside it can't be had");
            let reason = ListenerDisabledReason::BindFailed;
            let slot = RemoteListenerSlot::disabled(transport, Some(addr.to_string()), reason);
            return record(slot);
        }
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

/// Wait for a port that somebody has, without an end: no 1.x server is served
/// there, so it is taken as soon as it is free. `waits` hears why, once for
/// each reason.
async fn until_free(
    transport: RemoteListenerTransport,
    addr: SocketAddr,
    waits: impl Fn(&io::Error),
    home: &impl Home,
) -> Retried {
    let probe = || probe_bind(transport, addr);
    let error = match probe() {
        Ok(()) => return Retried::Bindable,
        Err(error) if !is_transient(&error) => return Retried::GaveUp(error),
        Err(error) => error,
    };
    waits(&error);
    let nobody_first: ComesFirst = Box::new(|| First::Gone);
    retry_until_bindable(error.kind(), nobody_first, probe, &waits, home.stops()).await
}

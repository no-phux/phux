//! A forward's registration on the server (`FORWARD_ANNOUNCE`, behind
//! `features_ext2.FORWARD_REGISTRY`): announced when it starts and again
//! after each reconnect, withdrawn when it stops here, and closed here when
//! another client stops it.
//!
//! The answer is held as the call itself and read without waiting where it
//! is needed ([`ForwardCall::try_take`]). The connection hands over a reply
//! before any frame that follows it, so by the time a `forward_stopped` for
//! the listener is seen, its id is known: no task stands between the answer
//! and the stop.

use std::sync::{Mutex, MutexGuard, PoisonError};

use phux_protocol::forward::{ForwardListener, ForwardSpec};

use super::{Forward, LocalForwards, Running};
use crate::control::forward::{self, ForwardCall, ListenerEvent};
use crate::control::{Event, Status};
use crate::runtime::Client;

/// Where a forward's registration on the server stands.
#[derive(Debug, Default)]
pub(super) enum Announced {
    /// Not registered: no registry, or not connected when started.
    #[default]
    No,
    /// `FORWARD_ANNOUNCE` sent on connection `epoch`; its answer is read
    /// from `call` once it is there.
    Pending {
        epoch: u64,
        call: ForwardCall<ForwardListener>,
    },
    /// Registered as listener `id` on connection `epoch`.
    Yes { epoch: u64, id: u64 },
    /// Stopped here.
    Closed,
}

impl Announced {
    /// Take in the answer if it has arrived.
    fn settle(&mut self) {
        let Self::Pending { epoch, call } = self else {
            return;
        };
        let epoch = *epoch;
        match call.try_take() {
            None => {}
            Some(Ok(listener)) => {
                *self = Self::Yes {
                    epoch,
                    id: listener.id,
                };
            }
            Some(Err(_)) => *self = Self::No,
        }
    }

    /// Whether it is registered, or being, on connection `epoch`.
    const fn current(&self, epoch: u64) -> bool {
        match self {
            Self::Pending { epoch: at, .. } | Self::Yes { epoch: at, .. } => *at == epoch,
            Self::No | Self::Closed => false,
        }
    }
}

fn lock(slot: &Mutex<Announced>) -> MutexGuard<'_, Announced> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Running {
    /// The server's listener id for it on connection `epoch`.
    fn registered_as(&self, epoch: u64) -> Option<u64> {
        let mut announced = lock(&self.announced);
        announced.settle();
        match *announced {
            Announced::Yes { epoch: at, id } if at == epoch => Some(id),
            _ => None,
        }
    }
}

/// A forward stopped here: the server forgets it too. An answer still on
/// its way is waited for on `handle`, and its listener stopped once known.
pub(super) fn withdraw(client: &Client, handle: &tokio::runtime::Handle, slot: &Mutex<Announced>) {
    let was = std::mem::replace(&mut *lock(slot), Announced::Closed);
    let epoch = client.connection_epoch();
    match was {
        Announced::Yes { epoch: at, id } if at == epoch => stop(client, id),
        Announced::Pending {
            epoch: at,
            mut call,
        } if at == epoch => match call.try_take() {
            Some(Ok(listener)) => stop(client, listener.id),
            Some(Err(_)) => {}
            None => {
                let client = client.clone();
                handle.spawn(async move {
                    if let Ok(listener) = call.await {
                        stop(&client, listener.id);
                    }
                });
            }
        },
        // A connection that ended took its registrations with it.
        _ => {}
    }
}

fn stop(client: &Client, id: u64) {
    // Nobody waits for the answer.
    let _ = client.with_control(|control| control.forward_stop(id));
}

impl LocalForwards {
    /// Act on one of the client's events: after a reconnect, announce every
    /// forward again; when another client stopped one, close it here, and
    /// return the forwards closed. Feed it every event the client takes.
    pub fn handle_event(&self, event: &Event) -> Vec<Forward> {
        if let Event::ConnectionOpened { connection_epoch } = event {
            self.event_epoch
                .store(*connection_epoch, std::sync::atomic::Ordering::Relaxed);
        }
        let current = self.event_epoch.load(std::sync::atomic::Ordering::Relaxed)
            == self.client.connection_epoch();
        if matches!(
            event,
            Event::StatusChanged(Status::Attached) | Event::ConnectionOpened { .. }
        ) {
            // An attach from an earlier connection, handed over late,
            // announces nothing: its stops may still follow.
            if !current {
                return Vec::new();
            }
            for running in self.lock().iter() {
                self.announce(running);
            }
            return Vec::new();
        }
        match forward::listener_event(event) {
            Some(ListenerEvent::Stopped { listener }) => {
                self.stopped(listener).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Close the forward the server knows as `listener`, already stopped
    /// there, on the connection the event came from.
    fn stopped(&self, listener: u64) -> Option<Forward> {
        let epoch = self.event_epoch.load(std::sync::atomic::Ordering::Relaxed);
        let mut running = self.lock();
        let at = running
            .iter()
            .position(|r| r.registered_as(epoch) == Some(listener))?;
        let stopped = running.remove(at);
        drop(running);
        // Stopped there already: closing here asks nothing of the server.
        *lock(&stopped.announced) = Announced::No;
        let forward = stopped.forward.clone();
        drop(stopped);
        Some(forward)
    }

    /// Register `running` with the server unless it already is, or is being,
    /// on this connection. Nothing is sent to a server without the registry.
    pub(super) fn announce(&self, running: &Running) {
        if self.client.status() != Status::Attached {
            return;
        }
        let epoch = self.client.connection_epoch();
        let mut announced = lock(&running.announced);
        announced.settle();
        if announced.current(epoch) || matches!(*announced, Announced::Closed) {
            return;
        }
        let spec = announcement(&running.forward);
        let call = self.client.with_control(|control| {
            if control.forward_registry_supported() {
                control.forward_announce(spec).ok()
            } else {
                None
            }
        });
        *announced = call.map_or(Announced::No, |call| Announced::Pending { epoch, call });
    }
}

/// How the server lists `forward`: where it listens here, what it reaches.
fn announcement(forward: &Forward) -> ForwardSpec {
    ForwardSpec {
        listen_host: forward.local.ip().to_string(),
        listen_port: forward.local.port(),
        host: forward.remote.host.clone(),
        port: forward.remote.port,
    }
}

#[cfg(test)]
#[path = "announce_tests.rs"]
mod tests;

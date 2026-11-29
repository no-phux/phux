//! A forward's registration on the server (`FORWARD_ANNOUNCE`, behind
//! `features_ext2.FORWARD_REGISTRY`): announced when it starts and again
//! after each reconnect, withdrawn when it stops here, and closed here when
//! another client stops it.

use std::sync::{Arc, Mutex, PoisonError};

use phux_protocol::forward::ForwardSpec;

use super::{Forward, LocalForwards, Running};
use crate::control::forward::{self, ListenerEvent};
use crate::control::{Event, Status};
use crate::runtime::Client;

/// Where a forward's registration on the server stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Announced {
    /// Not registered: no registry, or not connected when started.
    #[default]
    No,
    /// `FORWARD_ANNOUNCE` sent on connection `epoch`, not yet answered.
    Pending(u64),
    /// Registered as listener `id` on connection `epoch`.
    Yes { epoch: u64, id: u64 },
    /// Stopped here: a late answer is stopped on the server too.
    Closed,
}

impl Running {
    fn announced(&self) -> std::sync::MutexGuard<'_, Announced> {
        self.announced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The server's listener id for it on the current connection.
    fn registered_as(&self, epoch: u64) -> Option<u64> {
        let announced = *self.announced();
        match announced {
            Announced::Yes { epoch: at, id } if at == epoch => Some(id),
            _ => None,
        }
    }
}

/// A forward stopped here: the server forgets it too, and an answer still
/// on its way is withdrawn when it lands.
pub(super) fn withdraw(client: &Client, slot: &Mutex<Announced>) {
    let was = std::mem::replace(
        &mut *slot.lock().unwrap_or_else(PoisonError::into_inner),
        Announced::Closed,
    );
    if let Announced::Yes { epoch, id } = was
        && client.connection_epoch() == epoch
    {
        // Nobody waits for the answer; a connection that ended took it.
        let _ = client.with_control(|control| control.forward_stop(id));
    }
}

impl LocalForwards {
    /// Act on one of the client's events: after a reconnect, announce every
    /// forward again; when another client stopped one, close it here and
    /// say which. Feed it every event the client takes.
    pub fn handle_event(&self, event: &Event) -> Option<Forward> {
        match event {
            Event::StatusChanged(Status::Attached) | Event::ConnectionOpened { .. } => {
                for running in self.lock().iter() {
                    self.announce(running);
                }
                None
            }
            _ => match forward::listener_event(event)? {
                ListenerEvent::Stopped { listener } => self.stopped(listener),
                ListenerEvent::Accepted { .. } => None,
            },
        }
    }

    /// Close the forward the server knows as `listener`, already stopped
    /// there.
    fn stopped(&self, listener: u64) -> Option<Forward> {
        let epoch = self.client.connection_epoch();
        let mut running = self.lock();
        let at = running
            .iter()
            .position(|r| r.registered_as(epoch) == Some(listener))?;
        let stopped = running.remove(at);
        drop(running);
        // Stopped there already: closing here asks nothing of the server.
        *stopped.announced() = Announced::No;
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
        let mut announced = running.announced();
        match *announced {
            Announced::Pending(at) | Announced::Yes { epoch: at, .. } if at == epoch => return,
            Announced::Closed => return,
            _ => {}
        }
        let spec = announcement(&running.forward);
        let call = self.client.with_control(|control| {
            if control.forward_registry_supported() {
                control.forward_announce(spec).ok()
            } else {
                None
            }
        });
        let Some(call) = call else {
            *announced = Announced::No;
            return;
        };
        *announced = Announced::Pending(epoch);
        drop(announced);
        let slot = Arc::clone(&running.announced);
        let client = self.client.clone();
        self.handle.spawn(async move {
            let answer = call.await;
            let mut announced = slot.lock().unwrap_or_else(PoisonError::into_inner);
            match (answer, *announced) {
                (Ok(listener), Announced::Pending(at)) if at == epoch => {
                    *announced = Announced::Yes {
                        epoch,
                        id: listener.id,
                    };
                }
                // Stopped here while the answer was on its way.
                (Ok(listener), Announced::Closed) => {
                    let _ = client.with_control(|control| control.forward_stop(listener.id));
                }
                (Err(_), Announced::Pending(at)) if at == epoch => *announced = Announced::No,
                _ => {}
            }
        });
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

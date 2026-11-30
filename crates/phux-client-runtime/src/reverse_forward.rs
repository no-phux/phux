//! Reverse forwards over one phux connection, like `ssh -R`.
//!
//! The server listens on its loopback (`FORWARD_LISTEN`,
//! `docs/ssh.md#forwarding-a-port`) and each connection it accepts is
//! served here by dialing a target on this machine
//! ([`forward::serve_accepted`]).
//!
//! A server listener lasts as long as the connection that made it. After a
//! reconnect [`ReverseForwards::relisten`] listens again on the same ports,
//! except the ones another client closed; one the server can no longer take
//! is dropped and the rest keep serving. A listener id names a listener only
//! on the connection that got it (a restarted server numbers from the start
//! again), so every id is kept with its connection's epoch and nothing is
//! ever stopped or matched by an id from an earlier connection.

use phux_protocol::forward::{ForwardListener, ForwardSpec};

use crate::control::Event;
use crate::control::forward::{self, ForwardError, ListenerEvent, LocalTarget};
use crate::runtime::Client;

/// One reverse forward as asked, and the listener the current connection
/// holds for it.
#[derive(Debug)]
struct Reverse {
    /// As the registry lists it.
    asked: ForwardSpec,
    /// What it dials here, as this client chose it.
    target: LocalTarget,
    /// The port asked for: the one first bound once there is one, so a
    /// reconnect listens where clients already connect.
    port: u16,
    /// The listener, with the epoch of the connection that holds it.
    held: Option<(u64, ForwardListener)>,
    /// Another client closed it, or the server could not take it again.
    ended: bool,
}

impl Reverse {
    fn spec(&self) -> ForwardSpec {
        ForwardSpec {
            listen_port: self.port,
            ..self.asked.clone()
        }
    }

    fn holds(&self, epoch: u64, id: u64) -> bool {
        self.held
            .as_ref()
            .is_some_and(|(at, listener)| *at == epoch && listener.id == id)
    }
}

/// A reverse forward the server would not listen for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReverseFailure {
    /// What was asked, with the port tried.
    pub spec: ForwardSpec,
    /// Why.
    pub error: ForwardError,
}

/// One reverse forward: where the server listens, and what it reaches here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReverseSpec {
    /// `localhost`, `127.0.0.1` or `::1` on the server.
    pub listen_host: String,
    /// The server's port; 0 lets it pick.
    pub listen_port: u16,
    /// What its connections reach on this machine.
    pub target: LocalTarget,
}

/// What a client event meant for the reverse forwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReverseEvent {
    /// A connection to a server listener, now `forward`: serve it by dialing
    /// `target` ([`forward::serve_accepted`]).
    Accepted {
        /// The forward to pump.
        forward: u64,
        /// What it reaches here, as this client asked.
        target: LocalTarget,
    },
    /// Another client closed the listener for `spec`; it is not listened on
    /// again.
    Closed {
        /// The forward as asked.
        spec: ForwardSpec,
    },
}

/// The reverse forwards of one client.
#[derive(Debug)]
pub struct ReverseForwards {
    client: Client,
    reverses: Vec<Reverse>,
    /// The connection the events handed to [`Self::handle_event`] come
    /// from: a stop queued before a reconnect still names that connection's
    /// listener, and must not be listened on again.
    event_epoch: u64,
}

impl ReverseForwards {
    /// Reverse forwards for `specs` over `client`; nothing is asked until
    /// [`Self::start`].
    #[must_use]
    pub fn new(client: Client, specs: Vec<ReverseSpec>) -> Self {
        let reverses = specs
            .into_iter()
            .map(|spec| {
                let (host, port) = spec.target.listed();
                Reverse {
                    port: spec.listen_port,
                    asked: ForwardSpec {
                        listen_host: spec.listen_host,
                        listen_port: spec.listen_port,
                        host,
                        port,
                    },
                    target: spec.target,
                    held: None,
                    ended: false,
                }
            })
            .collect();
        let event_epoch = client.connection_epoch();
        Self {
            client,
            reverses,
            event_epoch,
        }
    }

    /// Listen for every one, all or none: after the first refusal the ones
    /// already made are stopped and the refusal returned.
    ///
    /// # Errors
    /// The first [`ReverseFailure`].
    pub async fn start(&mut self) -> Result<(), ReverseFailure> {
        let epoch = self.client.connection_epoch();
        for at in 0..self.reverses.len() {
            if let Err(failure) = self.listen(at, epoch).await {
                self.stop_all(epoch);
                return Err(failure);
            }
        }
        Ok(())
    }

    /// After a reconnect, listen again for every one nobody closed. One the
    /// server refuses (another program took its port, say) is dropped and
    /// returned; the others keep serving. One the connection lost again
    /// before the answer is left for the next reconnect.
    pub async fn relisten(&mut self) -> Vec<ReverseFailure> {
        let epoch = self.client.connection_epoch();
        let mut failed = Vec::new();
        for at in 0..self.reverses.len() {
            // Whatever it held belongs to an earlier connection.
            self.reverses[at].held = None;
            if self.reverses[at].ended {
                continue;
            }
            match self.listen(at, epoch).await {
                Ok(()) => {}
                // The connection went again: the next reconnect retries.
                Err(failure) if lost(&failure.error) => {}
                Err(failure) => {
                    self.reverses[at].ended = true;
                    failed.push(failure);
                }
            }
        }
        failed
    }

    async fn listen(&mut self, at: usize, epoch: u64) -> Result<(), ReverseFailure> {
        let spec = self.reverses[at].spec();
        match forward::listen(&self.client, spec.clone()).await {
            Ok(listener) => {
                let reverse = &mut self.reverses[at];
                reverse.port = listener.spec.listen_port;
                reverse.held = Some((epoch, listener));
                Ok(())
            }
            Err(error) => Err(ReverseFailure { spec, error }),
        }
    }

    /// Stop the listeners this connection made, after one failed.
    fn stop_all(&mut self, epoch: u64) {
        for reverse in &mut self.reverses {
            let Some((at, listener)) = reverse.held.take() else {
                continue;
            };
            if at == epoch {
                // Nobody waits for the answer; the connection's end stops it anyway.
                let _ = self
                    .client
                    .with_control(|control| control.forward_stop(listener.id));
            }
        }
    }

    /// What `event` means here: a connection to serve, or a listener another
    /// client closed. Feed it every event the client takes.
    pub fn handle_event(&mut self, event: &Event) -> Option<ReverseEvent> {
        if let Event::ConnectionOpened { connection_epoch } = event {
            self.event_epoch = *connection_epoch;
        }
        let event = forward::listener_event(event)?;
        let id = match event {
            ListenerEvent::Accepted { listener, .. } | ListenerEvent::Stopped { listener } => {
                listener
            }
        };
        let epoch = self.event_epoch;
        let reverse = self.reverses.iter_mut().find(|r| r.holds(epoch, id))?;
        match event {
            ListenerEvent::Accepted { forward, .. } => Some(ReverseEvent::Accepted {
                forward,
                target: reverse.target.clone(),
            }),
            ListenerEvent::Stopped { .. } => {
                reverse.held = None;
                reverse.ended = true;
                Some(ReverseEvent::Closed {
                    spec: reverse.asked.clone(),
                })
            }
        }
    }

    /// Each listener held now, with the forward as asked.
    #[must_use]
    pub fn listening(&self) -> Vec<(ForwardSpec, ForwardListener)> {
        self.reverses
            .iter()
            .filter_map(|r| {
                let (_, listener) = r.held.as_ref()?;
                Some((r.asked.clone(), listener.clone()))
            })
            .collect()
    }

    /// Whether none is left to serve: every one closed or dropped (true for
    /// none at all).
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.reverses.iter().all(|r| r.ended)
    }
}

/// The connection, not the server, failed the call: nothing was refused.
const fn lost(error: &ForwardError) -> bool {
    matches!(
        error,
        ForwardError::NotConnected | ForwardError::Disconnected
    )
}

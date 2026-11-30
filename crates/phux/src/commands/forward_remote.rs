//! `phux forward -R`: the server listens on its loopback and each
//! connection there reaches a port on this machine, like `ssh -R`
//! (`docs/ssh.md#forwarding-a-port`). After a reconnect it listens on the
//! same ports again, except the ones another client closed.

use std::process::ExitCode;
use std::sync::Arc;

use phux_client_runtime::control::Event;
use phux_client_runtime::control::forward::{self, ForwardError, ListenerEvent};
use phux_client_runtime::runtime::Client;
use phux_protocol::forward::{ForwardListener, ForwardSpec};

use super::forward::Spec;

/// The server addresses `-R` may listen on: its loopback, nothing else.
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

/// Check one parsed `-R`: the bind address is the server's loopback.
pub(super) fn check(spec: &Spec) -> Result<(), String> {
    if LOOPBACK.contains(&spec.bind.as_str()) {
        Ok(())
    } else {
        Err(format!(
            "the server listens only on its loopback (localhost, 127.0.0.1, or [::1]), not {}",
            spec.bind
        ))
    }
}

/// One `-R` and the listener the current connection holds for it.
struct Reverse {
    spec: Spec,
    /// The port asked for: the one first bound once there is one, so a
    /// reconnect listens where clients already connect.
    port: u16,
    listener: Option<ForwardListener>,
    /// Another client closed it: it is not listened on again.
    closed: bool,
}

impl Reverse {
    fn new(spec: &Spec) -> Self {
        Self {
            spec: spec.clone(),
            port: spec.local_port,
            listener: None,
            closed: false,
        }
    }

    fn wire_spec(&self) -> ForwardSpec {
        ForwardSpec {
            listen_host: self.spec.bind.clone(),
            listen_port: self.port,
            host: self.spec.host.clone(),
            port: self.spec.port,
        }
    }

    fn target(&self) -> String {
        forward::target_label(&self.spec.host, self.spec.port)
    }

    fn holds(&self, id: u64) -> bool {
        self.listener.as_ref().is_some_and(|held| held.id == id)
    }
}

/// Every `-R` of one run.
pub(super) struct Reverses(Vec<Reverse>);

impl Reverses {
    /// Listen for every `-R`, all or none; with none, nothing is asked.
    pub(super) async fn start(client: &Client, specs: &[Spec]) -> Result<Self, ExitCode> {
        let mut reverses = Self(specs.iter().map(Reverse::new).collect());
        if specs.is_empty() {
            return Ok(reverses);
        }
        if !client.with_control(|control| control.forward_registry_supported()) {
            error!(
                "the server does not advertise FORWARD_REGISTRY: upgrade phux on that host, or \
                 set `[forward] tcp = true` in its config"
            );
            return Err(ExitCode::FAILURE);
        }
        reverses.relisten(client).await.map_err(|why| {
            error!("{why}");
            ExitCode::FAILURE
        })?;
        Ok(reverses)
    }

    /// One line per listener: where the server listens, what it reaches
    /// here, and when the server could take only one loopback family.
    pub(super) fn print_listening(&self) {
        for reverse in &self.0 {
            let Some(listener) = &reverse.listener else {
                continue;
            };
            let there =
                forward::target_label(&listener.spec.listen_host, listener.spec.listen_port);
            outln!(
                "Forwarding {there} on the server to {} here; Ctrl-C stops",
                reverse.target()
            );
            if reverse.spec.bind == "localhost" && listener.spec.listen_host != "localhost" {
                warn!(
                    "the server could not also listen on [::1]:{}; only {there} reaches {}",
                    listener.spec.listen_port,
                    reverse.target()
                );
            }
        }
    }

    /// Listen again for every `-R` nobody closed, all or none: a new
    /// connection holds no listener.
    pub(super) async fn relisten(&mut self, client: &Client) -> Result<(), String> {
        for at in 0..self.0.len() {
            if self.0[at].closed {
                continue;
            }
            let reverse = &mut self.0[at];
            match forward::listen(client, reverse.wire_spec()).await {
                Ok(listener) => {
                    reverse.port = listener.spec.listen_port;
                    reverse.listener = Some(listener);
                }
                Err(err) => {
                    let wanted = forward::target_label(&reverse.spec.bind, reverse.port);
                    self.stop_all(client);
                    return Err(format!("the server cannot listen on {wanted}: {err}"));
                }
            }
        }
        Ok(())
    }

    /// Stop the listeners already made, after one failed.
    fn stop_all(&mut self, client: &Client) {
        for listener in self
            .0
            .iter_mut()
            .filter_map(|reverse| reverse.listener.take())
        {
            // Nobody waits for the answer; the connection's end stops it anyway.
            let _ = client.with_control(|control| control.forward_stop(listener.id));
        }
    }

    /// Serve an accepted connection, or forget a listener another client
    /// closed, for good.
    pub(super) fn on_event(&mut self, client: &Arc<Client>, event: &Event) {
        let Some(event) = forward::listener_event(event) else {
            return;
        };
        let id = match event {
            ListenerEvent::Accepted { listener, .. } | ListenerEvent::Stopped { listener } => {
                listener
            }
        };
        // A listener from before a reconnect, or one this run never made.
        let Some(reverse) = self.0.iter_mut().find(|reverse| reverse.holds(id)) else {
            return;
        };
        match event {
            ListenerEvent::Accepted { forward, .. } => {
                let (host, port) = (reverse.spec.host.clone(), reverse.spec.port);
                tokio::spawn(carry(Arc::clone(client), forward, host, port));
            }
            ListenerEvent::Stopped { .. } => {
                reverse.listener = None;
                reverse.closed = true;
                warn!(
                    "another client closed forward listener {id}; nothing more reaches {}",
                    reverse.target()
                );
            }
        }
    }

    /// Whether another client closed every `-R` (true for a run with none).
    pub(super) fn all_closed(&self) -> bool {
        self.0.iter().all(|reverse| reverse.closed)
    }
}

/// One accepted connection: dial the target here, then pump both ways.
async fn carry(client: Arc<Client>, id: u64, host: String, port: u16) {
    match forward::serve_accepted(&client, id, &host, port).await {
        // A lost connection is reported once, by the event loop.
        Ok(()) | Err(ForwardError::Disconnected | ForwardError::NotConnected) => {}
        Err(err) => warn!("{}: {err}", forward::target_label(&host, port)),
    }
}

#[cfg(test)]
mod tests {
    use super::{Reverse, Reverses, Spec, check};

    fn spec(bind: &str) -> Spec {
        Spec {
            bind: bind.to_owned(),
            local_port: 8080,
            host: "localhost".to_owned(),
            port: 3000,
        }
    }

    #[test]
    fn a_reverse_forward_binds_only_the_servers_loopback() {
        for bind in ["localhost", "127.0.0.1", "::1"] {
            assert_eq!(check(&spec(bind)), Ok(()), "{bind}");
        }
        for bind in ["0.0.0.0", "::", "example.com", "10.0.0.5"] {
            assert!(check(&spec(bind)).is_err(), "{bind}");
        }
    }

    #[test]
    fn a_run_is_over_only_when_every_reverse_was_closed() {
        let mut reverses = Reverses(vec![Reverse::new(&spec("localhost"))]);
        assert!(!reverses.all_closed());
        reverses.0[0].closed = true;
        assert!(reverses.all_closed());
        assert!(Reverses(Vec::new()).all_closed());
    }
}

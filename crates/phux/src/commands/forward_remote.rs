//! `phux forward -R`: the server listens on its loopback and each
//! connection there reaches a port on this machine, like `ssh -R`
//! (`docs/ssh.md#forwarding-a-port`), through the client runtime's
//! [`ReverseForwards`]. After a reconnect it listens on the same ports
//! again, except the ones another client closed; one the server can no
//! longer take is dropped with a warning and the rest keep serving.

use std::process::ExitCode;
use std::sync::Arc;

use phux_client_runtime::control::Event;
use phux_client_runtime::control::forward::{self, ForwardError, LocalTarget};
use phux_client_runtime::reverse_forward::{
    ReverseEvent, ReverseFailure, ReverseForwards, ReverseSpec,
};
use phux_client_runtime::runtime::Client;
use phux_protocol::forward::ForwardSpec;

use super::forward::Spec;

/// The server addresses `-R` may listen on: its loopback, nothing else.
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

/// Check one parsed `-R`: the bind address is the server's loopback, and a
/// Unix socket target is one this platform can dial.
pub(super) fn check(spec: &Spec) -> Result<(), String> {
    if !LOOPBACK.contains(&spec.bind.as_str()) {
        return Err(format!(
            "the server listens only on its loopback (localhost, 127.0.0.1, or [::1]), not {}",
            spec.bind
        ));
    }
    if spec.unix && cfg!(not(unix)) {
        return Err(format!(
            "{} is a Unix socket, which this platform cannot reach",
            spec.host
        ));
    }
    Ok(())
}

/// The `-R` as the client runtime takes it: what it reaches here is decided
/// from the user's own spelling of the target.
fn reverse_spec(spec: &Spec) -> ReverseSpec {
    let target = if spec.unix {
        LocalTarget::Unix(spec.host.clone())
    } else {
        LocalTarget::Tcp {
            host: spec.host.clone(),
            port: spec.port,
        }
    };
    ReverseSpec {
        listen_host: spec.bind.clone(),
        listen_port: spec.local_port,
        target,
    }
}

fn target(spec: &ForwardSpec) -> String {
    forward::target_label(&spec.host, spec.port)
}

fn refusal(failure: &ReverseFailure) -> String {
    let wanted = forward::target_label(&failure.spec.listen_host, failure.spec.listen_port);
    format!("the server cannot listen on {wanted}: {}", failure.error)
}

/// Every `-R` of one run.
pub(super) struct Reverses(ReverseForwards);

impl Reverses {
    /// Listen for every `-R`, all or none; with none, nothing is asked.
    pub(super) async fn start(client: &Client, specs: &[Spec]) -> Result<Self, ExitCode> {
        let mut reverses = ReverseForwards::new(
            Client::clone(client),
            specs.iter().map(reverse_spec).collect(),
        );
        if specs.is_empty() {
            return Ok(Self(reverses));
        }
        if !client.with_control(|control| control.forward_registry_supported()) {
            error!(
                "the server does not advertise FORWARD_REGISTRY: upgrade phux on that host, or \
                 set `[forward] tcp = true` in its config"
            );
            return Err(ExitCode::FAILURE);
        }
        let wants_unix = specs.iter().any(|spec| spec.unix);
        if wants_unix && !client.with_control(|control| control.forward_unix_supported()) {
            error!(
                "the server is too old to listen for a forward to a Unix socket here (it does \
                 not advertise FORWARD_UNIX): upgrade phux on that host"
            );
            return Err(ExitCode::FAILURE);
        }
        reverses.start().await.map_err(|failure| {
            error!("{}", refusal(&failure));
            ExitCode::FAILURE
        })?;
        Ok(Self(reverses))
    }

    /// One line per listener: where the server listens, what it reaches
    /// here, and when the server could take only one loopback family.
    pub(super) fn print_listening(&self) {
        for (asked, listener) in self.0.listening() {
            let there =
                forward::target_label(&listener.spec.listen_host, listener.spec.listen_port);
            outln!(
                "Forwarding {there} on the server to {} here; Ctrl-C stops",
                target(&asked)
            );
            if asked.listen_host == "localhost" && listener.spec.listen_host != "localhost" {
                warn!(
                    "the server could not also listen on [::1]:{}; only {there} reaches {}",
                    listener.spec.listen_port,
                    target(&asked)
                );
            }
        }
    }

    /// Listen again after a reconnect; a port the server can no longer take
    /// is dropped with a warning, and the others keep serving.
    pub(super) async fn relisten(&mut self) {
        for failure in self.0.relisten().await {
            warn!(
                "{}; nothing more reaches {} that way",
                refusal(&failure),
                target(&failure.spec)
            );
        }
    }

    /// Serve an accepted connection, or forget a listener another client
    /// closed, for good.
    pub(super) fn on_event(&mut self, client: &Arc<Client>, event: &Event) {
        match self.0.handle_event(event) {
            Some(ReverseEvent::Accepted { forward, target }) => {
                tokio::spawn(carry(Arc::clone(client), forward, target));
            }
            Some(ReverseEvent::Closed { spec }) => warn!(
                "another client closed the forward from the server's port {}; nothing more \
                 reaches {}",
                spec.listen_port,
                target(&spec)
            ),
            None => {}
        }
    }

    /// Whether none is left: every `-R` closed or dropped (true for a run
    /// with none).
    pub(super) fn all_closed(&self) -> bool {
        self.0.is_done()
    }
}

/// One accepted connection: dial the target here, then pump both ways.
async fn carry(client: Arc<Client>, id: u64, target: LocalTarget) {
    match forward::serve_accepted(&client, id, &target).await {
        // A lost connection is reported once, by the event loop.
        Ok(()) | Err(ForwardError::Disconnected | ForwardError::NotConnected) => {}
        Err(err) => warn!("{}: {err}", target.label()),
    }
}

#[cfg(test)]
mod tests {
    use super::{Spec, check};

    fn spec(bind: &str) -> Spec {
        Spec {
            bind: bind.to_owned(),
            local_port: 8080,
            host: "localhost".to_owned(),
            port: 3000,
            unix: false,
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
}

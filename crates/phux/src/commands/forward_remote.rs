//! `phux forward -R`: the server listens on its loopback and each
//! connection there reaches a port on this machine, like `ssh -R`
//! (`docs/ssh.md#forwarding-a-port`). Runs until Ctrl-C, or until another
//! client closes every listener; after a reconnect it listens on the same
//! ports again.

use std::process::ExitCode;
use std::sync::Arc;

use phux_client_runtime::control::forward::{self, ForwardError, ListenerEvent};
use phux_client_runtime::control::{Event, Status};
use phux_client_runtime::runtime::Client;
use phux_protocol::forward::{ForwardListener, ForwardSpec};

use super::forward::{Activity, Spec, unreachable_server};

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
}

impl Reverse {
    fn new(spec: &Spec) -> Self {
        Self {
            spec: spec.clone(),
            port: spec.local_port,
            listener: None,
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
}

/// Listen for every `-R`, all or none.
async fn listen_all(client: &Client, reverses: &mut [Reverse]) -> Result<(), String> {
    for reverse in reverses.iter_mut() {
        match forward::listen(client, reverse.wire_spec()).await {
            Ok(listener) => {
                reverse.port = listener.spec.listen_port;
                reverse.listener = Some(listener);
            }
            Err(err) => {
                let wanted = forward::target_label(&reverse.spec.bind, reverse.port);
                stop_all(client, reverses);
                return Err(format!("the server cannot listen on {wanted}: {err}"));
            }
        }
    }
    Ok(())
}

/// Stop the listeners already made, after one failed.
fn stop_all(client: &Client, reverses: &mut [Reverse]) {
    for listener in reverses
        .iter_mut()
        .filter_map(|reverse| reverse.listener.take())
    {
        // Nobody waits for the answer; the connection's end stops it anyway.
        let _ = client.with_control(|control| control.forward_stop(listener.id));
    }
}

pub(super) async fn serve(client: &Arc<Client>, activity: &Activity, specs: &[Spec]) -> ExitCode {
    if !client.with_control(|control| control.forward_registry_supported()) {
        error!(
            "the server does not advertise FORWARD_REGISTRY: upgrade phux on that host, or set \
             `[forward] tcp = true` in its config"
        );
        return ExitCode::FAILURE;
    }
    let mut reverses: Vec<Reverse> = specs.iter().map(Reverse::new).collect();
    if let Err(why) = listen_all(client, &mut reverses).await {
        error!("{why}");
        return ExitCode::FAILURE;
    }
    print_listening(&reverses);
    let mut lost = false;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return ExitCode::SUCCESS,
            () = activity.0.notified() => {}
        }
        for event in client.take_events() {
            if let Err(code) = on_event(client, &mut reverses, &mut lost, event).await {
                return code;
            }
        }
        if !lost && reverses.iter().all(|reverse| reverse.listener.is_none()) {
            info!("every listener was closed");
            return ExitCode::SUCCESS;
        }
        if client.status().is_terminal() {
            return unreachable_server(client);
        }
    }
}

/// One line per listener: where the server listens, what it reaches here.
fn print_listening(reverses: &[Reverse]) {
    for reverse in reverses {
        let Some(listener) = &reverse.listener else {
            continue;
        };
        let there = forward::target_label(&listener.spec.listen_host, listener.spec.listen_port);
        outln!(
            "Forwarding {there} on the server to {} here; Ctrl-C stops",
            reverse.target()
        );
    }
}

/// Act on one client event; `Err` ends the run with that status.
async fn on_event(
    client: &Arc<Client>,
    reverses: &mut [Reverse],
    lost: &mut bool,
    event: Event,
) -> Result<(), ExitCode> {
    if let Some(event) = forward::listener_event(&event) {
        on_listener_event(client, reverses, event);
        return Ok(());
    }
    match event {
        // Once per outage: every failed redial reports again.
        Event::ConnectionLost { .. } if !*lost => {
            *lost = true;
            warn!("lost the phux connection; the server stopped listening, reconnecting");
        }
        // A new connection holds no listener: listen again.
        Event::StatusChanged(Status::Attached) if *lost => {
            *lost = false;
            listen_all(client, reverses).await.map_err(|why| {
                error!("reconnected, but {why}");
                ExitCode::FAILURE
            })?;
            info!("reconnected; the server listens again");
        }
        _ => {}
    }
    Ok(())
}

/// Serve an accepted connection, or forget a listener another client closed.
fn on_listener_event(client: &Arc<Client>, reverses: &mut [Reverse], event: ListenerEvent) {
    let id = match event {
        ListenerEvent::Accepted { listener, .. } | ListenerEvent::Stopped { listener } => listener,
    };
    let Some(reverse) = reverses
        .iter_mut()
        .find(|reverse| reverse.listener.as_ref().is_some_and(|held| held.id == id))
    else {
        // A listener from before a reconnect, or already forgotten.
        return;
    };
    match event {
        ListenerEvent::Accepted { forward, .. } => {
            let (host, port) = (reverse.spec.host.clone(), reverse.spec.port);
            tokio::spawn(carry(Arc::clone(client), forward, host, port));
        }
        ListenerEvent::Stopped { .. } => {
            reverse.listener = None;
            warn!(
                "another client closed forward listener {id}; nothing more reaches {}",
                reverse.target()
            );
        }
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
    use super::{Spec, check};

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
}

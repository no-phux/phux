//! The ports of this computer that `phux forward` was asked for.

use std::sync::Arc;
use std::time::Duration;

use phux_client::blocks::forward::{Calls, Here, How};
use phux_client_runtime::local_forward::{Port, bind_loopback};
use phux_config::machine_policy::MachinePolicy;
use phux_protocol::v2::forward::Reach;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::commands::forward::{Plan, Spec};

/// Listen for all that `plan` has, or say why one can't.
pub(super) fn all(plan: &Plan, server: &watch::Sender<Option<Calls>>) -> Result<Vec<Here>, String> {
    let policy = MachinePolicy::read();
    let policy = policy.transport("forward", None);
    policy.map_err(|why| format!("cannot listen: {why}"))?;
    let how = How {
        server: server.subscribe(),
        // While the server is away the ports here refuse.
        waits: Duration::ZERO,
        say: Arc::new(|why| warn!("{why}")),
    };
    let mut all = Vec::new();
    for spec in &plan.local {
        let listens = listen(spec).and_then(|one| Here::new(vec![one], reach(spec), how.clone()));
        let at = || format!("{}:{}", spec.bind, spec.local_port);
        all.push(listens.map_err(|why| format!("cannot listen on {}: {why}", at()))?);
    }
    // A pane's port keeps its number here when that is free.
    for &port in &plan.pane_ports {
        let no = |why: String| format!("cannot forward the pane's port {port}: {why}");
        let listens = bind_loopback(port, Port::Prefer).map_err(|why| no(why.to_string()))?;
        let host = "localhost".to_owned();
        let here = Here::new(listens, Reach::Tcp { host, port }, how.clone());
        all.push(here.map_err(|why| no(why.to_string()))?);
    }
    Ok(all)
}

fn listen(spec: &Spec) -> std::io::Result<TcpListener> {
    let listener = std::net::TcpListener::bind((spec.bind.as_str(), spec.local_port))?;
    listener.set_nonblocking(true)?;
    TcpListener::from_std(listener)
}

fn reach(spec: &Spec) -> Reach {
    let host = spec.host.clone();
    if spec.unix {
        Reach::Unix(host)
    } else {
        let port = spec.port;
        Reach::Tcp { host, port }
    }
}

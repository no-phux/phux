//! The `[[satellites]]` entry the loopback hub tests point at a satellite,
//! and 1.x servers for the testkit's rig of several hosts.

use std::net::SocketAddr;

use phux_server_testkit::hosts::{Dial, Home, Started, Starter};

use super::*;

pub(super) fn satellite_entry(name: &str, port: u16) -> SatelliteConfigEntry {
    SatelliteConfigEntry {
        name: name.to_owned(),
        endpoint: format!("ws://127.0.0.1:{port}"),
        enabled: true,
        token_file: None,
        cert_fingerprint: None,
        client_cert: None,
        client_key: None,
        color: None,
        link: None,
    }
}

/// Where a satellite on this machine listens.
pub(super) fn loopback(port: u16) -> SocketAddr {
    ([127, 0, 0, 1], port).into()
}

/// 1.x servers: one that dials another is a hub, and any other a satellite.
#[derive(Default)]
pub(super) struct Servers {
    /// What a satellite's session runs, in a PTY, if anything.
    pub(super) seed: Option<LaunchCommand>,
    /// The session a hub starts with.
    pub(super) hub_session: Option<String>,
}

impl Starter for Servers {
    type Running = (oneshot::Sender<()>, ServerTask);

    async fn start(&self, _: &str, home: &Home, dials: &[Dial]) -> Started<Self::Running> {
        if dials.is_empty() {
            let started = spawn_satellite_runtime(home.socket(), self.seed.clone()).await;
            let (port, shutdown, task) = started;
            return Started {
                running: (shutdown, task),
                takes_links_at: Some(loopback(port)),
            };
        }
        let entry = |dial: &Dial| satellite_entry(&dial.name, dial.at.port());
        let satellites = dials.iter().map(entry).collect();
        let session = self.hub_session.as_deref();
        let running = spawn_hub_with_session(home.socket(), satellites, session);
        drop(wait_for_raw_socket(&home.socket(), STEP_DEADLINE).await);
        Started {
            running,
            takes_links_at: None,
        }
    }

    async fn stop(&self, (shutdown, task): Self::Running) {
        stop(shutdown, task).await;
    }
}

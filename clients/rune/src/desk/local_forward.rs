//! A `localhost` link in another machine's pane names that machine, so
//! opening it here forwards its port first (`docs/ssh.md#opening-links`):
//! through this window's own phux connection, on the same port when it is
//! free here, reused by the next click, listed in the palette, and gone with
//! the connection. A sign-in that comes back to a `localhost` port forwards
//! exactly that port.
//!
//! Nothing is dialed to check: a refusal at the far end (a viewer without
//! input, nothing listening) is said from the first connection it stops.
//! The other ports a forwarded link's pane serves are offered ([`ports`]).

mod ports;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub(crate) use phux_client_runtime::local_forward::Open;
use phux_client_runtime::local_forward::open::{broken, out_of_reach};
use phux_client_runtime::local_forward::{LocalForwards, Report};
use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::{Desk, NoticeKind};
use crate::palette::{Item, Target};

/// This connection's forwards; replaced with it, which stops them all.
#[derive(Debug)]
pub(crate) struct Forwards {
    running: Option<LocalForwards>,
    /// What running forwards could not carry, in words, from their thread.
    broken: (Sender<String>, Receiver<String>),
    /// The panes forwards came from, and the other ports they serve.
    ports: ports::Ports,
}

impl Default for Forwards {
    fn default() -> Self {
        Self {
            running: None,
            broken: channel(),
            ports: ports::Ports::default(),
        }
    }
}

impl Desk {
    /// Forward what `open` needs from `terminal`'s machine, then open it.
    /// True when it opened. A pane on a linked machine behind the server is
    /// out of reach: forwards stop at the server.
    pub(super) fn forward_then(&mut self, terminal: &ResourceId, open: &Open, tx: &mut Tx) -> bool {
        let machine = self.machines.label().to_owned();
        if let Some(why) = out_of_reach(terminal, &machine) {
            self.say(NoticeKind::Error, why);
            return false;
        }
        let forwarded = self
            .local_forwards()
            .and_then(|forwards| open.forward(forwards, &machine));
        match forwarded {
            Ok(url) => {
                self.forwarded_from(terminal, open.port());
                self.open_forwarded(&url, tx)
            }
            Err(why) => {
                self.say(NoticeKind::Error, why);
                false
            }
        }
    }

    /// Forward loopback `host:port` from this window's server, preserving the
    /// exact normalized loopback host so `[::1]` or specific `127/8` targets
    /// never fall back to a different listener.
    #[cfg_attr(
        not(feature = "opencode-view"),
        expect(dead_code, reason = "only an OpenCode timeline forwards on its own")
    )]
    pub(crate) fn forward_loopback_host(
        &mut self,
        host: &str,
        port: u16,
    ) -> Result<SocketAddr, String> {
        let remote = phux_client_runtime::local_forward::Remote::loopback_host(host, port);
        self.local_forwards()?
            .ensure_remote(remote, phux_client_runtime::local_forward::Port::Prefer)
            .map_err(|error| error.to_string())
    }

    /// The connection's forwards, started on first use. A machine policy
    /// that turns forwarding off here refuses, as `phux forward` does.
    fn local_forwards(&mut self) -> Result<&LocalForwards, String> {
        if let Some(refusal) = phux_config::machine_policy::MachinePolicy::read()
            .refusal(phux_config::machine_policy::Feature::Forwarding)
        {
            return Err(format!("Not forwarded: {refusal}"));
        }
        if self.connection.forwards.running.is_none() {
            let started = self.start_forwards()?;
            self.connection.forwards.running = Some(started);
        }
        self.connection
            .forwards
            .running
            .as_ref()
            .ok_or_else(|| super::notice::NOT_CONNECTED.to_owned())
    }

    fn start_forwards(&self) -> Result<LocalForwards, String> {
        let client = self
            .connection
            .client
            .as_deref()
            .ok_or(super::notice::NOT_CONNECTED)?
            .clone();
        let machine = self.machines.label().to_owned();
        let sender = self.connection.forwards.broken.0.clone();
        let waker = self.waker.clone();
        let report: Report = Arc::new(move |failure| {
            let _ = sender.send(broken(&machine, &failure));
            if let Some(waker) = &waker {
                waker();
            }
        });
        LocalForwards::new(client, report)
            .map_err(|err| format!("Couldn't start forwarding ports: {err}"))
    }

    /// Say what running forwards could not carry. True when a notice went up.
    pub(super) fn pump_forwards(&mut self) -> bool {
        let broken: Vec<String> = self.connection.forwards.broken.1.try_iter().collect();
        let changed = !broken.is_empty();
        for why in broken {
            self.say(NoticeKind::Error, why);
        }
        changed
    }

    /// Open a forwarded link. On a phone app it stays in the app: iOS
    /// suspends an app the system browser covers, and the forward with it.
    fn open_forwarded(&mut self, url: &str, tx: &mut Tx) -> bool {
        if let Some(native) = self.native.as_mut() {
            native.in_app_urls.push(url.to_owned());
            return true;
        }
        match tx.open_url(url) {
            Ok(()) => true,
            Err(error) => {
                self.say(NoticeKind::Error, format!("Couldn't open {url}: {error}"));
                false
            }
        }
    }

    /// The palette's rows for the running forwards: each one stops it, and
    /// one more stops them all.
    pub(super) fn forward_items(&self) -> Vec<Item> {
        let Some(running) = &self.connection.forwards.running else {
            return Vec::new();
        };
        let forwards = running.list();
        let machine = self.machines.label();
        let mut items: Vec<Item> = forwards
            .iter()
            .map(|forward| Item {
                title: format!(
                    "Forwarding localhost:{} → {machine}:{}{}",
                    forward.local.port(),
                    forward.remote.port,
                    self.served_mark(forward.remote.port),
                ),
                detail: "stop".to_owned(),
                kind: "forward",
                target: Target::StopForward(forward.local),
            })
            .collect();
        if forwards.len() > 1 {
            items.push(Item {
                title: "Stop all forwards".to_owned(),
                detail: format!("{} ports from {machine}", forwards.len()),
                kind: "forward",
                target: Target::StopForwards,
            });
        }
        items
    }

    /// Hand the forwards one of the connection's events: a reconnect
    /// announces them to the server again, and a forward another client
    /// stopped (`phux forward close`) closes here and is said. True when a
    /// notice went up.
    pub(super) fn forward_event(&mut self, event: &phux_client_runtime::control::Event) -> bool {
        let Some(running) = &self.connection.forwards.running else {
            return false;
        };
        let stopped = running.handle_event(event);
        let machine = self.machines.label().to_owned();
        for forward in &stopped {
            self.features
                .opencode
                .invalidate_forward(forward.local.port());
            let words = format!(
                "Another client stopped forwarding localhost:{} → {machine}:{}",
                forward.local.port(),
                forward.remote.port
            );
            self.say(NoticeKind::Info, words);
        }
        !stopped.is_empty()
    }

    /// Stop the forward on `local`, or every one.
    pub(super) fn stop_forward(&mut self, local: Option<SocketAddr>) {
        let Some(running) = &self.connection.forwards.running else {
            return;
        };
        let stopped_ports: Vec<u16> = local.map_or_else(
            || running.list().into_iter().map(|f| f.local.port()).collect(),
            |local| vec![local.port()],
        );
        let words = match local {
            Some(local) if running.close(local) => {
                format!("Stopped forwarding localhost:{}", local.port())
            }
            Some(local) => format!("localhost:{} was not being forwarded", local.port()),
            None => {
                running.close_all();
                "Stopped every forward".to_owned()
            }
        };
        for port in stopped_ports {
            self.features.opencode.invalidate_forward(port);
        }
        self.retire_ports();
        self.say(NoticeKind::Info, words);
    }
}

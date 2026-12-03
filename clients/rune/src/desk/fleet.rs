//! The other machines, watched while the galaxy is open: one
//! read-only connection each (no attach, no views), folding its topology and
//! agent events the way this window folds its own, so their agents show as
//! its stars, and each one's agent stats ([`crate::creature`]), as
//! this window's own. Nothing is watched while it is closed.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use phux_client_runtime::control::{ControlOptions, Status, Topology};
use phux_client_runtime::{Client, ClientOptions, Runtime, Target};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::RolePolicy;

use super::Desk;
use super::link::Wake;
use crate::activity::Activities;
use crate::creature::{self, Stats};

mod handoff;
mod projection;
pub(super) use handoff::Handoff;
pub(crate) use projection::{Agent, Machine};

/// One other machine's server, as a watch sees it.
#[derive(Debug)]
pub(crate) struct Watch {
    client: Arc<Client>,
    topology: Option<Topology>,
    /// The original HELLO and epoch of the cached topology, not the latest
    /// identity sampled by a later navigation callback.
    scope: Option<WatchScope>,
    activities: Activities,
    status: Status,
    stats: Stats,
    /// Whether the stats key has been asked for on this connection.
    asked: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct WatchScope {
    server: Vec<u8>,
    epoch: u64,
}

impl WatchScope {
    fn capture(client: &Client, epoch: u64) -> Option<Self> {
        client.with_control(|control| {
            if control.connection_epoch() != epoch {
                return None;
            }
            Some(Self {
                server: control.server()?.id.clone(),
                epoch,
            })
        })
    }

    fn is_current(&self, client: &Client) -> bool {
        client.with_control(|control| {
            !control.status().is_terminal()
                && control.connection_epoch() == self.epoch
                && control.server().map(|server| server.id.as_slice())
                    == Some(self.server.as_slice())
        })
    }
}

impl Watch {
    /// Its agents, ids tagged with the machine so they never meet this
    /// window's own; `None` until its topology has arrived.
    pub(crate) fn agents(&self, machine: Option<&str>, now: f64) -> Option<Vec<Agent>> {
        let topology = self.topology.as_ref()?;
        let agents = projection::agents_on(
            topology,
            &self.activities,
            Some(&self.client),
            (&self.stats, now),
        );
        Some(tag(agents, machine))
    }

    /// Answering, as far as the last observation says.
    pub(crate) const fn online(&self) -> bool {
        self.topology.is_some() && !self.status.is_terminal()
    }
}

/// Mark `agents` as `machine`'s, with ids that cannot meet another server's.
fn tag(mut agents: Vec<Agent>, machine: Option<&str>) -> Vec<Agent> {
    let name = machine.unwrap_or(crate::machines::LOCAL).to_owned();
    for agent in &mut agents {
        agent.machine = machine.map(str::to_owned);
        agent.here = false;
        if let Some(id) = agent.terminal.local_id() {
            agent.id = ResourceId::satellite(name.clone(), id);
        }
    }
    agents
}

#[derive(Default)]
pub(crate) struct Fleet {
    pub watches: HashMap<Option<String>, Watch>,
    /// Machines that could not be dialed this time the views were open.
    refused: HashSet<Option<String>>,
    /// This window's own machine's agent stats, and the client asked for them.
    pub here: Stats,
    here_client: Weak<Client>,
}

/// Ask `client` for the stats key, true once asked; take any value it sent.
/// The runtime keeps the key subscribed across reattaches.
fn take_stats(client: &Client, asked: &mut bool, stats: &mut Stats, now: f64) -> bool {
    if !*asked {
        *asked = client
            .with_control(|control| control.watch_global_metadata(creature::KEY.to_owned()))
            != 0;
    }
    let mut changed = false;
    for value in
        client.with_control(phux_client_runtime::control::ControlPlane::take_global_metadata)
    {
        if value.key == creature::KEY {
            *stats = Stats::parse(value.value.as_deref(), now);
            changed = true;
        }
    }
    changed
}

impl Desk {
    /// Open, drain and close watches. True when any machine's agents changed.
    pub(super) fn tick_fleet(&mut self) -> bool {
        if !self.galaxy.open {
            self.fleet.watches.clear();
            self.fleet.refused.clear();
            return false;
        }
        let others = self.watchable();
        self.fleet.watches.retain(|host, _| others.contains(host));
        for host in others {
            if !self.fleet.watches.contains_key(&host) && !self.fleet.refused.contains(&host) {
                match self.watch_machine(host.as_deref()) {
                    Some(watch) => {
                        self.fleet.watches.insert(host, watch);
                    }
                    None => {
                        self.fleet.refused.insert(host);
                    }
                }
            }
        }
        self.watch_own_stats();
        let mut changed = false;
        for watch in self.fleet.watches.values_mut() {
            let mut observation = watch.client.take_activity();
            if observation.status != watch.status {
                // A new connection subscribes afresh.
                watch.asked = false;
                changed = true;
            }
            watch.status = observation.status;
            changed |= take_stats(
                &watch.client,
                &mut watch.asked,
                &mut watch.stats,
                self.clock,
            );
            if observation.status == Status::Attached
                && let Some(topology) = observation.topology.take()
                && let Some(scope) =
                    WatchScope::capture(&watch.client, observation.connection_epoch)
            {
                changed |= watch.topology.as_ref() != Some(&topology)
                    || watch.scope.as_ref() != Some(&scope);
                watch.topology = Some(topology);
                watch.scope = Some(scope);
            }
            for event in &observation.events {
                changed |= watch.activities.apply(event, &[]);
            }
        }
        changed
    }

    /// This window's own connection's stats, asked for once per client;
    /// [`Desk::take_globals`] drains them.
    fn watch_own_stats(&mut self) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let fleet = &mut self.fleet;
        if !Weak::ptr_eq(&fleet.here_client, &Arc::downgrade(&client)) {
            fleet.here = Stats::default();
            // Remembered by the runtime, and asked again on every attach.
            let _ = client
                .with_control(|control| control.watch_global_metadata(creature::KEY.to_owned()));
            fleet.here_client = Arc::downgrade(&client);
        }
    }

    /// Every machine but this window's that a window can dial: this computer
    /// when the window is on a remote, and each registered host with a direct
    /// route.
    fn watchable(&self) -> Vec<Option<String>> {
        let current = &self.machines.current;
        let local = current.is_some().then_some(None);
        let remotes = self
            .machines
            .hosts
            .iter()
            .filter(|host| !host.ssh_only && !host.paused && Some(&host.name) != current.as_ref())
            .map(|host| Some(host.name.clone()));
        local.into_iter().chain(remotes).collect()
    }

    fn watch_machine(&self, host: Option<&str>) -> Option<Watch> {
        let target = match host {
            Some(host) => Target::resolve(host, None).ok()?,
            None => Target::uds(self.launch.socket.clone().ok()?),
        };
        let client = Runtime::connect(
            target,
            ClientOptions {
                control: ControlOptions {
                    client_name: "phux-rune-fleet".to_owned(),
                    viewport: (0, 0),
                    attach: None,
                    attach_role: Some(RolePolicy::PRIMARY),
                    auto_attach_foreign_spawns: false,
                    subscribe_agent_sessions: false,
                    ..ControlOptions::default()
                },
                ..ClientOptions::default()
            },
        )
        .ok()?;
        let client = Arc::new(client);
        if let Some(waker) = self.waker.clone() {
            client.set_listener(Arc::new(Wake(waker)));
        }
        Some(Watch {
            client,
            topology: None,
            scope: None,
            activities: Activities::default(),
            status: Status::Idle,
            stats: Stats::default(),
            asked: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Mark;

    fn agent(id: u32) -> Agent {
        Agent {
            id: ResourceId::local(id),
            terminal: ResourceId::local(id),
            machine: None,
            here: true,
            kind: None,
            session: "work".into(),
            name: "agent".into(),
            mark: Mark::Working,
            project: None,
            work: None,
        }
    }

    #[test]
    fn another_machines_agents_keep_their_terminal_but_never_share_an_id() {
        let here = agent(9);
        let there = tag(vec![agent(9)], Some("powerhouse-1")).remove(0);
        assert_ne!(
            here.id, there.id,
            "the same @9 on two servers is two agents"
        );
        assert_eq!(
            there.terminal,
            ResourceId::local(9),
            "opened by its own server's id"
        );
        assert_eq!(there.machine.as_deref(), Some("powerhouse-1"));
        assert!(!there.here);
        let local = tag(vec![agent(9)], None).remove(0);
        assert_eq!(local.machine, None, "this computer, seen from a remote");
        assert_ne!(local.id, here.id);
    }
}

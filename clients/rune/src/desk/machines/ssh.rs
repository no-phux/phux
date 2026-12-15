//! The machines in your ssh config, and setting several up one after
//! another: the onboarding step ticks a few, the Machines sheet presses one.
//! Each goes through `phux host add --install`, which installs phux there,
//! starts its server and registers it.

use std::collections::{HashMap, HashSet};

use super::super::{Desk, NoticeKind};
use super::Machines;
use crate::machines::{self, Add};

#[derive(Debug, Default)]
pub struct Ssh {
    /// The `Host` aliases in `~/.ssh/config`, read with each listing.
    pub hosts: Vec<String>,
    /// The ssh destinations the onboarding step has ticked.
    pub picked: HashSet<String>,
    /// Adds waiting for the one running to finish.
    queue: Vec<Add>,
    /// Why a destination couldn't be set up, until it's tried again.
    failed: HashMap<String, String>,
}

/// Where one offered machine has got to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offered {
    /// Not started; ticked or not.
    Pick(bool),
    Waiting,
    /// Being set up, and its latest step.
    Running(String),
    Done,
    Failed(String),
}

impl Machines {
    /// What the step offers, in order: `(ssh destination, name)` for each
    /// host in the ssh config, then each tailnet machine not already one.
    pub fn offered(&self) -> Vec<(String, String)> {
        let config = self
            .ssh
            .hosts
            .iter()
            .map(|alias| (alias.clone(), alias.clone()));
        let tailnet = self
            .peers
            .iter()
            .filter(|peer| peer.online && !self.ssh.hosts.contains(&peer.name))
            .map(|peer| (peer.ssh_host.clone(), peer.name.clone()));
        config.chain(tailnet).collect()
    }

    /// The ssh config's hosts not yet registered, nor offered from the tailnet.
    pub fn unregistered_ssh(&self) -> impl Iterator<Item = &String> {
        let peer = |alias: &String| self.peers.iter().any(|peer| &peer.name == alias);
        self.ssh
            .hosts
            .iter()
            .filter(move |alias| !self.set_up(alias) && !peer(alias))
    }

    fn set_up(&self, target: &str) -> bool {
        self.hosts
            .iter()
            .any(|host| host.name == target || host.ssh.as_deref() == Some(target))
    }

    pub fn offer_state(&self, target: &str) -> Offered {
        if self.request.as_ref().is_some_and(|r| r.target == target) {
            let step = self.adding.clone();
            return Offered::Running(step.unwrap_or_else(|| "Finishing…".to_owned()));
        }
        if self.set_up(target) {
            Offered::Done
        } else if self.ssh.queue.iter().any(|add| add.target == target) {
            Offered::Waiting
        } else if let Some(why) = self.ssh.failed.get(target) {
            Offered::Failed(why.clone())
        } else {
            Offered::Pick(self.ssh.picked.contains(target))
        }
    }

    fn enqueue(&mut self, add: Add) {
        self.ssh.failed.remove(&add.target);
        self.ssh.queue.push(add);
        self.next_queued();
    }

    /// Start the next waiting add once the last one has finished and been
    /// listed.
    pub(super) fn next_queued(&mut self) {
        if self.adding.is_none() && self.request.is_none() && !self.ssh.queue.is_empty() {
            let add = self.ssh.queue.remove(0);
            self.add(add);
        }
    }

    /// The failed add, with why kept beside its row.
    pub(super) fn take_failed(&mut self, error: &str) -> Option<Add> {
        let request = self.request.take()?;
        self.ssh
            .failed
            .insert(request.target.clone(), error.to_owned());
        Some(request)
    }
}

impl Desk {
    /// List again, reading the ssh config afresh.
    pub fn list_machines(&mut self) {
        self.machines.refresh();
    }

    pub fn pick_machine(&mut self, target: &str) {
        self.machines.ssh.failed.remove(target);
        let picked = &mut self.machines.ssh.picked;
        if !picked.remove(target) {
            picked.insert(target.to_owned());
        }
    }

    /// Set up every ticked machine, one after another.
    pub fn set_up_picked(&mut self) {
        let list = &mut self.machines;
        for (target, name) in list.offered() {
            if list.offer_state(&target) != Offered::Pick(true) {
                continue;
            }
            let peer = machines::peer_for(&list.peers, &target).is_some();
            list.enqueue(Add {
                name: peer.then_some(name),
                tailnet: peer,
                target,
                code: None,
            });
        }
        list.ssh.picked.clear();
    }

    /// A host from the ssh config, pressed in the Machines sheet.
    pub fn add_ssh_host(&mut self, alias: &str) {
        if !matches!(
            self.machines.offer_state(alias),
            Offered::Pick(_) | Offered::Failed(_)
        ) {
            return;
        }
        self.machines.enqueue(Add {
            target: alias.to_owned(),
            name: None,
            tailnet: false,
            code: None,
        });
    }

    /// An add finished. The window stays where it is, and the sidebar opens
    /// the machine to show its sessions beside this one's, a click away:
    /// moving the window would open some session there and send the next
    /// keys to another computer. Only the machine the window is on, set up
    /// again with new credentials, reconnects.
    pub(super) fn landed(&mut self, host: &str) {
        if self.machines.current.as_deref() == Some(host) {
            let open = self.machines.open;
            self.rebuild(Some(host.to_owned()), None);
            self.machines.open = open;
            self.machines.outcome = Some(Ok(format!("{host} is set up.")));
            return;
        }
        let words = format!("{host} is set up. Its sessions are in the sidebar.");
        self.machines.outcome = Some(Ok(words.clone()));
        let group = format!("host:{host}");
        if self.views.fold(&group) != Some(false) {
            self.toggle_fold(&group, true);
        }
        // The registry may not list it yet; its group lists it now.
        self.machines.peek(Some(host.to_owned()), self.clock);
        if !self.machines.open {
            self.say(NoticeKind::Info, words);
        }
    }
}

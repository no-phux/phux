//! Adding, pausing, recolouring and removing machines from the sheet.

use super::super::Desk;
use crate::machines::{self, Add, Peer};

impl Desk {
    /// The typed field can start setup; aliases need no guessed syntax check.
    pub(crate) fn can_setup_machine(&self) -> bool {
        self.machines.adding.is_none() && !self.machines.field.text.trim().is_empty()
    }

    /// `me@host` from the field, set up over the ssh trust you already have.
    pub fn add_typed_machine(&mut self) {
        // The button, drawn keys and target-bound UIKit Return share admission.
        // A held action must not overwrite a previous outcome or error.
        if !self.can_setup_machine() {
            return;
        }
        let target = self.machines.field.text.trim().to_owned();
        // The tailnet authenticates its peers' addresses, so typing one's
        // full name is the same as pressing its row.
        let peer = machines::peer_for(&self.machines.peers, &target);
        let name = peer.map(|peer| peer.name.clone());
        self.machines.add(Add {
            tailnet: peer.is_some(),
            target,
            name,
            code: None,
        });
    }

    /// First press asks; the row's second answer removes. The window can't
    /// stay on a machine it no longer knows, so that one goes home first.
    pub fn ask_remove(&mut self, name: Option<String>) {
        self.machines.removing = name;
    }

    /// Open `name`'s colour swatches, or close them.
    pub fn pick_color(&mut self, name: Option<String>) {
        self.machines.picking = name.filter(|name| self.machines.picking.as_ref() != Some(name));
    }

    pub fn recolor_machine(&mut self, name: String, id: &'static str) {
        self.machines.picking = None;
        self.machines.recolor(name, id);
    }

    /// Pause `name` or resume it. Like a removal, the window leaves a
    /// machine it is about to stop dialing.
    pub fn pause_machine(&mut self, name: String, paused: bool) {
        if paused && self.machines.current.as_ref() == Some(&name) {
            self.switch_machine(None);
            self.machines.open = true;
        }
        self.machines.pause(name, paused);
    }

    pub fn remove_machine(&mut self, name: String) {
        if self.machines.current.as_ref() == Some(&name) {
            self.switch_machine(None);
            self.machines.open = true;
        }
        self.machines.remove(name);
    }

    pub fn add_peer(&mut self, peer: &Peer) {
        self.machines.add(Add {
            target: peer.ssh_host.clone(),
            name: Some(peer.name.clone()),
            tailnet: true,
            code: None,
        });
    }
}

//! Which version of the protocol a phone speaks with its computer: 2 where
//! that answers, else 1.x, whose view then does as it always did. Nobody has
//! to choose. Where both servers run, the person can look at the older one.

use std::sync::Arc;

use phux_client::blocks::{Computer, State, Tries};
use phux_client_runtime::Target;
use phux_client_runtime::control::Status;

use super::{Aside, OnPhone};
use crate::desk::Desk;
use crate::desk::link::Replacement;
use crate::desk::phone::Phone;
use crate::two::Two;

/// What this app calls itself, on either version.
const NAME: &str = "phux-rune";

impl Desk {
    /// Look for protocol 2 at `target`. `false`: the view of 1.x connects.
    pub(in crate::desk) fn meet_two(&mut self, target: &Target) -> bool {
        if self.phone.is_none() {
            return false;
        }
        if let Some(on) = self.phone.as_ref().and_then(Phone::two)
            && on.target.as_ref() == Some(target)
        {
            on.two.computer.look();
            return on.aside.is_none();
        }
        let Some(waker) = self.waker.clone() else {
            return false;
        };
        let wake = Arc::new(move || waker());
        let computer = Computer::open(target.clone(), NAME, Tries::default(), wake);
        let Ok(computer) = computer else {
            return false;
        };
        let two = Two::new(computer, self.machines.label().to_owned());
        let mut on = OnPhone::new(two);
        on.target = Some(target.clone());
        if let Some(native) = &mut self.native {
            native.presence = None;
            if let Some(live) = &mut native.live {
                live.forget();
            }
        }
        self.leave_two();
        self.put_two(Box::new(on));
        true
    }

    /// Step aside for the view of 1.x when only that server is there, and
    /// come back when it was updated.
    pub(in crate::desk) fn choose_version(&mut self) {
        let now = self.connection.status;
        let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) else {
            return;
        };
        let was = std::mem::replace(&mut on.old, now);
        match (on.two.computer.state(), on.aside) {
            (State::Old, None) => self.show_old(Aside::OnlyOld),
            (State::Here(_), Some(Aside::OnlyOld)) => self.show_new(),
            // The 1.x server went, or takes no such app any more: the new one
            // may stand in its place.
            (State::Old, Some(Aside::OnlyOld)) if now != was && now != Status::Attached => {
                on.two.computer.look();
            }
            _ => {}
        }
    }

    /// Show the 1.x server of this computer.
    pub(crate) fn show_old(&mut self, why: Aside) {
        // What was asked is about blocks that go off the screen.
        self.retire_pending();
        let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) else {
            return;
        };
        on.aside = Some(why);
        if let Some(target) = on.target.clone() {
            self.connect_old(target);
        }
    }

    /// Show protocol 2 again.
    pub(crate) fn show_new(&mut self) {
        if let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) {
            on.aside = None;
        }
        self.replace_connection(Replacement::Retry);
    }

    /// The app is in front again, or on another network. `false`: there is
    /// nothing on protocol 2 to look after.
    pub(in crate::desk) fn resume_two(&self) -> bool {
        let Some(on) = self.phone.as_ref().and_then(Phone::two) else {
            return false;
        };
        on.two.computer.moved();
        on.aside.is_none()
    }
}

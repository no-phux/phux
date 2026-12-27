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
pub(super) const NAME: &str = "phux-rune";

/// Where the computers are kept whose older sessions the person chose.
const OLDER: &str = "older_sessions";

impl Desk {
    /// Look for protocol 2 at `target`. `false`: the view of 1.x connects.
    pub(in crate::desk) fn meet_two(&mut self, target: &Target) -> bool {
        if self.phone.is_none() {
            return false;
        }
        if let Some(on) = self.paired(target) {
            on.two.computer.look();
            let shown = self.on_two();
            shown.inspect(|on| on.two.computer.look());
            return shown.is_some();
        }
        let Some(waker) = self.waker.clone() else {
            return false;
        };
        let wake = Arc::new(move || waker());
        let computer = Computer::open(target.clone(), NAME, Tries::default(), wake);
        let Ok(computer) = computer else {
            return false;
        };
        let name = self.machines.label().to_owned();
        let is_older = self.older_sessions().contains(&name);
        let mut on = OnPhone::new(Two::new(computer, name));
        on.aside = is_older.then_some(Aside::Chosen);
        on.target = Some(target.clone());
        if let Some(native) = &mut self.native {
            native.presence = None;
            if let Some(live) = &mut native.live {
                live.forget();
            }
        }
        self.leave_two();
        self.put_two(Box::new(on));
        !is_older
    }

    /// What there is of the computer at `target`, also behind one that it has
    /// linked.
    fn paired(&self, target: &Target) -> Option<&OnPhone> {
        let slot = &self.phone.as_ref()?.two;
        let on = slot.behind.as_deref().or(self.phone.as_ref()?.two());
        on.filter(|on| on.target.as_ref() == Some(target))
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
            // The older server they chose is not there any more.
            (State::Here(welcome), Some(Aside::Chosen))
                if !welcome.old_too && now.is_terminal() =>
            {
                self.show_new();
            }
            _ => {}
        }
    }

    /// The computers whose older sessions the person chose.
    pub(crate) fn older_sessions(&self) -> Vec<String> {
        self.prefs.get(OLDER).unwrap_or_default()
    }

    /// Keep what the person chose for this computer, for when the app starts
    /// again.
    fn keep_choice(&mut self, is_older: bool) {
        let name = self.machines.label().to_owned();
        let mut names = self.older_sessions();
        if names.contains(&name) == is_older {
            return;
        }
        names.retain(|other| *other != name);
        names.extend(is_older.then_some(name));
        let _ = self.prefs.set(OLDER, &names);
    }

    /// Show the 1.x server of this computer.
    pub(crate) fn show_old(&mut self, why: Aside) {
        // What was asked is about blocks that go off the screen.
        self.retire_pending();
        if why == Aside::Chosen {
            self.keep_choice(true);
        }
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
        self.keep_choice(false);
        if let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) {
            on.aside = None;
        }
        self.replace_connection(Replacement::Retry);
    }

    /// The app is in front again, or on another network. `false`: there is
    /// nothing on protocol 2 to look after.
    pub(in crate::desk) fn resume_two(&self) -> bool {
        let Some(phone) = &self.phone else {
            return false;
        };
        if let Some(behind) = &phone.two.behind {
            behind.two.computer.moved();
        }
        let Some(on) = phone.two() else {
            return false;
        };
        on.two.computer.moved();
        on.aside.is_none()
    }
}

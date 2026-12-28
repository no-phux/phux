//! The switch of a board that starts the next task by itself: who may turn it,
//! what the next server gets of it at an upgrade, and the start itself. After a
//! restart it is off. The rules are in
//! [`auto`](super::super::auto).

use std::sync::Weak;

use phux_core::PrincipalId;
use phux_core::block::{Attribution, Evidence, Opaque, Party};
use phux_resource::creator::{Call, CallFailed, Hold, Refused};
use phux_resource::now_unix_ms;
use serde_json::Value;

use super::super::auto::{Auto, Look};
use super::super::record::Mission;
use super::{AUTO_ADD, FORMAT, Room, lock};
use crate::commands::verbs::codes;

/// Agents at once, at the most.
const MOST: u32 = 32;

/// A task to start, and the words of it that the owner saw.
pub(super) type Next = (u32, String);

#[derive(Debug, Default)]
pub(super) struct Switch {
    auto: Option<Auto>,
    /// The next server has it, so this one starts nothing.
    is_away: bool,
}

/// Whether the owner says this, here: a guest and a paired device come with a
/// credential, and could lose their right while the board goes on.
fn is_the_owner(from: &Attribution) -> bool {
    match (from.party.known(), from.evidence.known()) {
        (Some(Party::Principal(who)), Some(Evidence::Issued)) => {
            who.known() == Some(&PrincipalId::Owner)
        }
        (Some(Party::Block(_)), Some(Evidence::Issued | Evidence::SameSession)) => true,
        _ => false,
    }
}

impl Switch {
    /// What the server before this one handed over.
    pub(super) fn carried(state: &Opaque) -> Self {
        Self {
            auto: serde_json::from_slice(&state.bytes).unwrap_or_default(),
            is_away: false,
        }
    }

    fn written(&self) -> Opaque {
        Opaque {
            format: FORMAT.into(),
            bytes: serde_json::to_vec(&self.auto).unwrap_or_default().into(),
        }
    }
}

impl Room {
    /// Change the switch. Not after it was handed over: whoever asked has to ask
    /// the next server.
    fn turn<T>(&self, change: impl FnOnce(&mut Option<Auto>) -> T) -> Result<T, Refused> {
        let mut switch = lock(&self.switch);
        if switch.is_away {
            return Err(Refused::new("the server is being replaced: try again"));
        }
        Ok(change(&mut switch.auto))
    }

    pub(super) fn turn_off(&self) -> Result<(), Refused> {
        self.turn(|auto| *auto = None)
    }

    /// Give it to the next server. If that never comes, this one goes on.
    pub(super) fn hand_over(&self) -> (Opaque, Hold) {
        let mut switch = lock(&self.switch);
        switch.is_away = true;
        let me = self.me.clone();
        let back = move || {
            if let Some(me) = me.upgrade() {
                lock(&me.switch).is_away = false;
            }
        };
        (switch.written(), Hold::new(back))
    }

    /// The switch as it stands, and the task to start now, as the owner saw it.
    pub(super) fn next(&self, look: &Look) -> (Option<Auto>, Option<Next>) {
        let looked = self.turn(|auto| {
            // It was for the session that the board was in then.
            *auto = auto.take().filter(|auto| auto.session == look.session);
            let next = auto
                .as_mut()
                .and_then(|auto| auto.next(look, now_unix_ms()));
            let next = look.tasks.iter().find(|task| Some(task.number) == next);
            let next = next.map(|task| (task.number, task.print.clone()));
            (auto.clone(), next)
        });
        looked.unwrap_or_else(|_| (lock(&self.switch).auto.clone(), None))
    }

    /// `auto` turns it on for the tasks that the caller saw, and `auto_add` adds
    /// one that the caller wrote.
    pub(super) fn switch(&self, call: &Call, look: &Look) -> Result<(), CallFailed> {
        let args: Value = serde_json::from_slice(&call.args.bytes).unwrap_or_default();
        let text = |name: &str| args[name].as_str().unwrap_or_default().to_owned();
        if !is_the_owner(&call.from) {
            let why =
                "only the owner lets tasks start by themselves, on the computer of this board";
            return Err(Refused::new(why).into());
        }
        if call.method.as_str() == AUTO_ADD {
            let number = super::acts::task(call)?;
            self.turn(|auto| {
                if let Some(auto) = auto.as_mut().filter(|auto| auto.session == look.session) {
                    auto.add(number, text("print"));
                }
            })?;
            return Ok(());
        }
        let with = self.with()?;
        if args["with"].as_str().is_some_and(|asked| asked != with) {
            return Err(Refused::new(format!("this board starts {with}")).into());
        }
        let most = text("most").parse().ok();
        let most = most.filter(|most| (1..=MOST).contains(most));
        let why = || Refused::new(format!("say how many at once, 1 to {MOST}, or `off`"));
        let most = most.ok_or_else(why)?;
        if text("print") != look.print() {
            let why = "the open tasks are others than you saw: look again";
            return Err(Refused::new(why).into());
        }
        // One switch for each mission: it moves here.
        let rooms: Vec<_> = lock(&self.rooms)
            .values()
            .filter_map(Weak::upgrade)
            .collect();
        let mut before = None;
        for room in &rooms {
            let was = room.turn(|auto| auto.take_if(|auto| auto.session == look.session))?;
            before = before.or(was);
            if room.block != self.block {
                room.look_again();
            }
        }
        let auto = Auto::new(look, most);
        let auto = match before {
            Some(before) => auto.after(before, look, now_unix_ms()),
            None => auto,
        };
        self.turn(|it| *it = Some(auto))?;
        Ok(())
    }

    /// Start the task that is next, and stop if that fails.
    pub(super) async fn start_next(&self, mission: &Mission, (number, print): Next) {
        let Err((code, why)) = self.run_start(mission, number, Some(&print)).await else {
            return;
        };
        // The next server finds out by itself.
        let _ = self.turn(|auto| {
            let Some(auto) = auto else { return };
            let is_taken = [codes::MISSION_ALREADY_STARTED, codes::MISSION_NOT_STARTABLE];
            if is_taken.contains(&code.as_str()) {
                auto.forget(number);
            } else if code == codes::MISSION_TASK_CHANGED {
                auto.stop(why);
            } else {
                auto.stop(format!("task {number} did not start: {why}"));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owner_is_the_owner() {
        let from = |party: Party, evidence: Evidence| Attribution {
            party: party.into(),
            evidence: evidence.into(),
            label: None,
        };
        let person = |id: PrincipalId| Party::Principal(id.into());
        let guest = PrincipalId::Credential("a".to_owned());
        assert!(is_the_owner(&from(
            person(PrincipalId::Owner),
            Evidence::Issued
        )));
        assert!(!is_the_owner(&from(person(guest), Evidence::Issued)));
        let by = phux_core::block::HostKey::from_bytes([1; 16]);
        let relayed = Evidence::Relayed { by };
        for no in [relayed, Evidence::Unconfirmed, Evidence::Imported] {
            assert!(!is_the_owner(&from(person(PrincipalId::Owner), no)));
        }
    }
}

//! The switch of a board that starts the next task by itself: who may turn it,
//! what the next server gets of it, and the start itself. The rules are in
//! [`auto`](super::super::auto).

use std::sync::Weak;

use phux_core::PrincipalId;
use phux_core::block::{Attribution, Evidence, Opaque, Party};
use phux_resource::creator::{Call, CallFailed, Hold, Refused};
use phux_resource::now_unix_ms;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::auto::{Auto, Look};
use super::super::record::Mission;
use super::{AUTO, AUTO_ADD, FORMAT, Room, lock};
use crate::commands::verbs::codes;

/// Agents at once, at the most.
pub(in super::super) const MOST: u32 = 32;

/// The switch as it goes to the next server, and what a later run is given.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Switch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) auto: Option<Auto>,
    /// The next server has it, so this one starts nothing.
    #[serde(skip)]
    is_away: bool,
}

/// Whether the owner says this, here: a guest and a paired device come with a
/// credential, and could lose their right while the board goes on.
fn is_the_owner(from: &Attribution) -> bool {
    let evidence = from.evidence.known();
    match from.party.known() {
        Some(Party::Principal(who)) => {
            who.known() == Some(&PrincipalId::Owner)
                && !matches!(
                    evidence,
                    None | Some(Evidence::Relayed { .. } | Evidence::Vouched { .. })
                )
        }
        Some(Party::Block(_)) => {
            matches!(evidence, Some(Evidence::Issued | Evidence::SameSession))
        }
        _ => false,
    }
}

impl Switch {
    /// What an earlier run of the board left.
    pub(super) fn left(saved: Option<&Opaque>) -> Self {
        let left = Self::carried(saved);
        Self {
            auto: left.auto.map(Auto::after_a_restart),
            ..left
        }
    }

    /// What the server before this one handed over.
    pub(super) fn carried(state: Option<&Opaque>) -> Self {
        let read = state.map(|state| serde_json::from_slice(&state.bytes));
        read.and_then(Result::ok).unwrap_or_default()
    }

    fn written(&self) -> Opaque {
        Opaque {
            format: FORMAT.into(),
            bytes: serde_json::to_vec(self).unwrap_or_default().into(),
        }
    }
}

impl Room {
    /// Change the switch, and keep what a later run has to know. Not after it
    /// was handed over: whoever asked has to ask the next server.
    fn turn<T>(&self, change: impl FnOnce(&mut Option<Auto>) -> T) -> Result<T, Refused> {
        let mut switch = lock(&self.switch);
        if switch.is_away {
            return Err(Refused::new("the server is being replaced: try again"));
        }
        let before = switch.auto.clone();
        let made = change(&mut switch.auto);
        if switch.auto != before {
            self.port.keep(switch.written());
        }
        drop(switch);
        Ok(made)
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

    /// The switch as it stands, and the task to start now.
    pub(super) fn next(&self, look: &Look) -> (Option<Auto>, Option<u32>) {
        let looked = self.turn(|auto| {
            // It was for the session that the board was in then.
            *auto = auto.take().filter(|auto| auto.session == look.session);
            let next = auto
                .as_mut()
                .and_then(|auto| auto.next(look, now_unix_ms()));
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
        debug_assert_eq!(call.method.as_str(), AUTO);
        self.with()?;
        let most = text("most").parse().ok();
        let most = most.filter(|most| (1..=MOST).contains(most));
        let most = most.ok_or_else(|| Refused::new(format!("say how many: 1 to {MOST}")))?;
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
    pub(super) async fn start_next(&self, mission: &Mission, number: u32) {
        let Err((code, why)) = self.run_start(mission, number).await else {
            return;
        };
        // The next server finds out by itself.
        let _ = self.turn(|auto| {
            let Some(auto) = auto else { return };
            let is_taken = [codes::MISSION_ALREADY_STARTED, codes::MISSION_NOT_STARTABLE];
            if is_taken.contains(&code.as_str()) {
                auto.forget(number);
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
        assert!(!is_the_owner(&from(person(PrincipalId::Owner), relayed)));
    }
}

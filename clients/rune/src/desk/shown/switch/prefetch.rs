//! A session's pane asked for before it is picked: the pointer resting on
//! its header, or the palette's highlight on it, is the intent to open it.
//! The stream casts no geometry vote (the session's programs and its other
//! viewers see nothing until it is opened), and one never opened ends a
//! few seconds later, or a moment after the pointer or palette leaves.

use std::time::Duration;

use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::super::super::Desk;

/// How long the pointer rests on a session before its pane is asked for:
/// longer than a pointer takes to cross a header on its way elsewhere.
const DWELL: f64 = 0.15;

/// How long a stream asked for ahead lasts unpicked.
const KEEP: f64 = 5.0;

/// How long it lasts once the pointer or the palette has left: time enough
/// to reach a row below the header.
const GRACE: f64 = 1.0;

#[derive(Default, Debug)]
pub(in crate::desk) struct Ahead {
    /// The session the pointer rests on, and since when.
    hover: Option<(String, f64)>,
    /// The stream asked for ahead.
    asked: Option<Asked>,
}

#[derive(Debug)]
struct Asked {
    pane: ResourceId,
    /// When it ends unpicked.
    until: f64,
    /// Whether a wake is set for `until`.
    woken: bool,
}

impl Desk {
    /// The pointer came onto session `name` (`over`) or left it. Resting
    /// there is the intent to open it ([`Self::prefetch_session`]).
    pub fn hover_session(&mut self, name: &str, over: bool, tx: &mut Tx) {
        let ahead = &mut self.connection.opening.switch.ahead;
        if over {
            // Coming on only starts the dwell: nothing drawn changes.
            tx.live_only();
            let clock = self.clock;
            match &mut ahead.hover {
                Some((at, since)) if at == name => *since = clock,
                Some((at, since)) => {
                    at.clear();
                    at.push_str(name);
                    *since = clock;
                }
                None => ahead.hover = Some((name.to_owned(), clock)),
            }
            tx.wake_after(Duration::from_secs_f64(DWELL));
            return;
        }
        if ahead.hover.as_ref().is_some_and(|(at, _)| at == name) {
            ahead.hover = None;
        }
        // Leaving may let a prefetched stream go, which the stage reads.
        self.let_prefetch_go();
    }

    /// A person is about to pick session `name`: ask for the stream of the
    /// pane it would open on, so the pick finds it published.
    pub fn prefetch_session(&mut self, name: &str) {
        let Some(pane) = self.ahead_of(name) else {
            return;
        };
        let until = self.clock + KEEP;
        let ahead = &mut self.connection.opening.switch.ahead;
        if let Some(asked) = ahead.asked.as_mut().filter(|a| a.pane == pane) {
            asked.until = until;
            asked.woken = false;
            return;
        }
        self.release_prefetch();
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let epoch = self.connection.view_epoch;
        let asked = client.with_control(|control| {
            control.status() == phux_client_runtime::control::Status::Attached
                && control.connection_epoch() == epoch
                && control.prefetch_terminal(&pane) != 0
        });
        if asked {
            self.connection.opening.switch.ahead.asked = Some(Asked {
                pane,
                until,
                woken: false,
            });
        }
    }

    /// The pane picking session `name` would open, when it is worth asking
    /// for ahead: another session's, not already on its way, on a link that
    /// is up.
    fn ahead_of(&self, name: &str) -> Option<ResourceId> {
        let topology = self.connection.topology.as_ref()?;
        let session = topology.session_named(name)?.id;
        let pending = self.pending().map(|(at, _)| at);
        if Some(session) == self.displayed_session()
            || Some(session) == pending
            || !self.link_is_up()
        {
            return None;
        }
        self.session_pane(session).filter(ResourceId::is_local)
    }

    /// The pointer or the palette left: what it asked for ends soon unless
    /// picked.
    pub(in crate::desk) fn let_prefetch_go(&mut self) {
        let clock = self.clock;
        if let Some(asked) = self.connection.opening.switch.ahead.asked.as_mut()
            && asked.until > clock + GRACE
        {
            asked.until = clock + GRACE;
            asked.woken = false;
        }
    }

    /// End the stream asked for ahead. One its session's switch adopted
    /// stays: the runtime knows it is no longer a prefetch.
    fn release_prefetch(&mut self) {
        let Some(asked) = self.connection.opening.switch.ahead.asked.take() else {
            return;
        };
        if let Some(client) = self.connection.client.clone() {
            client.with_control(|control| control.release_prefetch(&asked.pane));
        }
    }

    /// Ask ahead for the session the pointer has rested on long enough, and
    /// end what was asked ahead once its time is up.
    pub(in crate::desk) fn tend_prefetch(&mut self, tx: &mut Tx) {
        let clock = self.clock;
        let ahead = &mut self.connection.opening.switch.ahead;
        let rested = (ahead.hover.as_ref()).is_some_and(|(_, since)| clock - since >= DWELL);
        if let Some((name, _)) = rested.then(|| ahead.hover.take()).flatten() {
            self.prefetch_session(&name);
        }
        let Some(asked) = self.connection.opening.switch.ahead.asked.as_mut() else {
            return;
        };
        if clock >= asked.until {
            self.release_prefetch();
        } else if !asked.woken {
            asked.woken = true;
            tx.wake_after(Duration::from_secs_f64(asked.until - clock));
        }
    }

    /// The pane asked for ahead, while it is.
    #[cfg(test)]
    pub(in crate::desk) fn prefetched(&self) -> Option<&ResourceId> {
        let asked = self.connection.opening.switch.ahead.asked.as_ref()?;
        Some(&asked.pane)
    }
}

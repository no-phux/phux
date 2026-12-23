//! What changed, as a 2.0 server would tell it.

use std::collections::BTreeSet;

use phux_core::SessionKey;

use super::picture::{changes, keep_left};
use super::{Compat1, Told1};
use crate::blocks::host::{HostChange, HostUpdate};
use crate::blocks::port::{At, Change, Update};

impl Compat1 {
    /// What changed since the last time, all that was told since at once, and
    /// what became of requests after it.
    pub fn told(&mut self) -> Vec<Told1> {
        self.settle_closes();
        let mut out = Vec::new();
        let open: Vec<_> = self.open.keys().copied().collect();
        for session in open {
            self.tell(session, &mut out);
        }
        self.tell_host(&mut out);
        self.over.clear();
        for (mut outcome, changed) in std::mem::take(&mut self.ended) {
            if let Ok(done) = &mut outcome.result {
                let view = |session| Some((session, self.open.get(&session)?.view));
                done.views = changed.into_iter().filter_map(view).collect();
            }
            out.push(Told1::Outcome(outcome));
        }
        out
    }

    fn settle_closes(&mut self) {
        let mut held = std::mem::take(&mut self.held);
        let now = self.now;
        held.retain_mut(|close| {
            let layout = self.layout(close.session);
            close.settle(now, |block| {
                let here = self.resources.contains_key(&block);
                let placed = layout.as_ref().is_some_and(|l| l.tab_of(block).is_some());
                here.then_some(placed)
            })
        });
        self.held = held;
    }

    fn tell(&mut self, session: SessionKey, out: &mut Vec<Told1>) {
        let Some(old) = self.open.get(&session) else {
            return;
        };
        let mut say = |at, changes| {
            let server = old.server;
            let update = Update {
                server,
                at,
                changes,
            };
            out.push(Told1::Session(session, update));
        };
        let Some(mut new) = self.picture(session) else {
            if !self.sessions.contains_key(&session) {
                say(At::View(old.view + 1), vec![Change::SessionGone]);
                self.open.remove(&session);
            }
            return;
        };
        (new.view, new.live) = (old.view, old.live);
        new.session.view = old.view;
        let here: BTreeSet<_> = new.blocks.iter().map(|row| row.block.key).collect();
        let gone = old.blocks.iter();
        let gone = gone.filter(|row| !here.contains(&row.block.key));
        let left: Vec<_> = gone.filter_map(|row| self.why_left(row, session)).collect();
        new.left.clone_from(&old.left);
        keep_left(&mut new.left, &left);
        let (stored, now) = changes(old, &new, left);
        if !stored.is_empty() {
            new.view += 1;
            new.session.view = new.view;
            say(At::View(new.view), stored);
        }
        if !now.is_empty() {
            new.live += 1;
            say(At::Live(new.live), now);
        }
        self.last = self.last.max(new.view).max(new.live);
        self.open.insert(session, new);
    }

    fn tell_host(&mut self, out: &mut Vec<Told1>) {
        let Some((old, mut new)) = self.host.as_ref().zip(self.lists()) else {
            return;
        };
        let mut lines_changed = Vec::new();
        for line in &old.sessions {
            let key = line.session.key;
            if new.sessions.iter().all(|other| other.session.key != key) {
                lines_changed.push(HostChange::SessionGone(line.host, key));
            }
        }
        let lines = new.sessions.iter();
        for line in lines.filter(|line| !old.sessions.contains(line)) {
            lines_changed.push(HostChange::Session(Box::new(line.clone())));
        }
        for line in &old.clients {
            let id = line.client.id;
            if new.clients.iter().all(|other| other.client.id != id) {
                lines_changed.push(HostChange::ClientGone(id));
            }
        }
        let lines = new.clients.iter();
        for line in lines.filter(|line| !old.clients.contains(line)) {
            lines_changed.push(HostChange::Client(line.clone()));
        }
        new.live = old.live;
        if !lines_changed.is_empty() {
            new.live += 1;
            out.push(Told1::Host(HostUpdate {
                server: new.server,
                live: new.live,
                changes: lines_changed,
            }));
        }
        self.last = self.last.max(new.live);
        self.host = Some(new);
    }
}

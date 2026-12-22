//! What happened, told from how the records differ.

use super::answer::{Event, Spot};
use super::rows::changes;
use super::work::Work;
use crate::block::model::Model;
use crate::block::open::Open;
use crate::block::run::CloseTarget;
use crate::keys::BlockKey;

impl Work<'_> {
    pub(super) fn events(&self) -> Vec<Event> {
        let mut out = Vec::new();
        for (was, is) in changes(
            &self.touched.sessions,
            &self.before.sessions,
            &self.model.sessions,
        ) {
            match (was, is) {
                (None, Some(new)) => out.push(Event::SessionMade(new.key)),
                (Some(old), None) => out.push(Event::SessionGone(old.key)),
                _ => {}
            }
        }
        for (was, is) in changes(&self.touched.tabs, &self.before.tabs, &self.model.tabs) {
            match (was, is) {
                (None, Some(new)) => out.push(Event::TabMade(new.key)),
                (Some(old), None) => out.push(Event::TabGone(old.key)),
                _ => {}
            }
        }
        // A block moves when its tab or session changes, and its own row
        // need not change for the first.
        let mut moved = self.touched.blocks.clone();
        for (was, is) in changes(&self.touched.tabs, &self.before.tabs, &self.model.tabs) {
            moved.extend(was.into_iter().chain(is).flat_map(|tab| tab.blocks()));
        }
        for key in moved {
            self.block_events(key, &mut out);
        }
        out.extend(self.gone.iter().map(|(key, why)| Event::Left(*key, *why)));
        self.close_events(&mut out);
        out
    }

    fn block_events(&self, key: BlockKey, out: &mut Vec<Event>) {
        let (Some(new), old) = (self.model.block(key), self.before.block(key)) else {
            return;
        };
        if old.is_none() {
            out.push(Event::Opened(key));
        } else if spot(self.before, key) != spot(&self.model, key) {
            out.push(Event::Moved(key));
        }
        let Some(run) = new.run.as_deref() else {
            return;
        };
        let old = old.and_then(|old| old.run.as_deref());
        if old.is_none_or(|old| (old.id, old.state) != (run.id, run.state)) {
            out.push(Event::RunChanged {
                block: key,
                run: run.id,
                state: run.state,
                outcome: run.outcome.as_ref().and_then(Open::known).cloned(),
            });
        }
    }

    fn close_events(&self, out: &mut Vec<Event>) {
        out.extend(self.landed.iter().copied().map(Event::CloseLanded));
        for (was, is) in changes(
            &self.touched.closes,
            &self.before.closes,
            &self.model.closes,
        ) {
            match (was, is) {
                (None, Some(new)) => out.push(Event::Closing {
                    close: new.close,
                    target: new.target,
                    until: new.until,
                }),
                (Some(old), None) if !self.landed.contains(&old.close) => {
                    // What it named ended by itself, or was closed with
                    // something larger: there is nothing left to undo.
                    out.push(if self.is_here(old.target) {
                        Event::CloseUndone(old.close)
                    } else {
                        Event::CloseLanded(old.close)
                    });
                }
                _ => {}
            }
        }
    }

    fn is_here(&self, target: CloseTarget) -> bool {
        match target {
            CloseTarget::Session(key) => self.model.session(key).is_some(),
            CloseTarget::Tab(key) => self.model.tab(key).is_some(),
            CloseTarget::Block(key) => self.model.block(key).is_some(),
        }
    }
}

fn spot(model: &Model, key: BlockKey) -> Option<Spot> {
    let session = model.block(key)?.session;
    Some((session, model.place(key)))
}

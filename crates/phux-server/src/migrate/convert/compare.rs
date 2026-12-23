//! Finds what the reader could not keep as it was.

use super::*;

impl Work<'_> {
    /// Every way in which the reader could not keep a record as it was, found
    /// by comparing both.
    pub(super) fn say_what_was_read(&mut self, renumbered: Vec<(BlockKey, u32)>) {
        let names = &self.names;
        let mut notes = self.old.misfiled.clone();
        self.say_of_sessions(&mut notes);
        for block in &self.rows.blocks {
            let Some(at) = names.block(block.key) else {
                continue;
            };
            if let Home::Unmatched { host_name, old_id } = &block.home {
                notes.push(Note::Remote {
                    block: at,
                    host: host_name.clone(),
                    number: *old_id,
                });
                continue;
            }
            let Some(old) = self.resource(block.key) else {
                continue;
            };
            if self.old.live.closing.contains(&old.key) {
                notes.push(Note::Closing { block: at.clone() });
            }
            if old.name != block.name {
                let (block, to) = (at.clone(), block.name.clone());
                notes.push(Note::RenamedBlock { block, to });
            }
            if old.session != block.session {
                notes.push(Note::MovedToParent {
                    block: at.clone(),
                    to: names.session(block.session),
                    parent: block
                        .bound_to
                        .and_then(|key| names.block(key))
                        .map(Box::new),
                });
            }
            let ends_with_another = old.kind.requires_parent();
            if ends_with_another && block.bound_to.is_none() {
                notes.push(Note::OnItsOwn { block: at.clone() });
            }
            // Of one that moved, no spot is left.
            let spots = names.spots(block.key);
            if spots.len() > 1 && block.detached.is_none() {
                let others = spots[1..].iter().map(|tab| (*tab).clone()).collect();
                notes.push(Note::OnlyFirstSpot { block: at, others });
            } else if !spots.is_empty() && old.session == block.session && block.detached.is_some()
            {
                notes.push(Note::NothingToShow { block: at });
            }
            let opened = !ends_with_another && old.provenance.parent.is_some();
            self.report.opened_from += usize::from(opened);
        }
        for (block, from) in renumbered {
            let block = names.block(block);
            notes.extend(block.map(|block| Note::Renumbered { block, from }));
        }
        self.note(notes);
    }

    fn say_of_sessions(&self, notes: &mut Vec<Note>) {
        let names = &self.names;
        let sessions: BTreeMap<_, _> = self.rows.sessions.iter().map(|s| (s.key, s)).collect();
        let tabs: BTreeMap<_, _> = self.rows.tabs.iter().map(|t| (t.key, t)).collect();
        for old in self.old.org.sessions() {
            let session = names.session(old.key);
            match sessions.get(&old.key) {
                None => notes.push(Note::EmptySession { session }),
                Some(new) if new.name != old.name => {
                    let to = new.name.clone();
                    notes.push(Note::RenamedSession { session, to });
                }
                Some(_) => {}
            }
            let layout = old
                .arrangement
                .and_then(|key| self.old.org.arrangement(&key));
            for group in layout.map_or(&[][..], |layout| &layout.groups) {
                let key = tab_key(old.key, group.id);
                let Some(tab) = names.tab(key) else {
                    continue;
                };
                match tabs.get(&key) {
                    None => notes.push(Note::EmptyTab { tab }),
                    Some(new) if new.name != group.name => {
                        let to = new.name.clone();
                        notes.push(Note::RenamedTab { tab, to });
                    }
                    Some(_) => {}
                }
            }
        }
    }
}

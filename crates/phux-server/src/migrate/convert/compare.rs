//! Finds what the reader could not keep as it was.

use super::*;

impl Work<'_> {
    /// Every way in which the reader could not keep a record as it was, found
    /// by comparing both.
    pub(super) fn say_what_was_read(&mut self) {
        let org = &self.old.org;
        let mut notes = Vec::new();
        let sessions: BTreeMap<_, _> = self.rows.sessions.iter().map(|s| (s.key, s)).collect();
        let tabs: BTreeMap<_, _> = self.rows.tabs.iter().map(|t| (t.key, t)).collect();
        for old in org.sessions() {
            match sessions.get(&old.key) {
                None => notes.push(Note::EmptySession {
                    session: old.key.into(),
                }),
                Some(new) if new.name != old.name => notes.push(Note::Renamed {
                    record: Record::Session(old.key).into(),
                    name: Some(new.name.clone()),
                }),
                Some(_) => {}
            }
            tabs_read(org, old, &tabs, &mut notes);
        }
        for block in &self.rows.blocks {
            match &block.home {
                Home::Unmatched { host_name, old_id } => notes.push(Note::Remote {
                    block: block.key.into(),
                    host: host_name.clone(),
                    number: *old_id,
                }),
                _ => notes.extend(self.resource(block.key).and_then(|old| moved(old, block))),
            }
            let Some(old) = self.resource(block.key) else {
                continue;
            };
            if old.name != block.name {
                notes.push(Note::Renamed {
                    record: Record::Block(block.key).into(),
                    name: block.name.clone(),
                });
            }
            if old.kind.requires_parent() && block.bound_to.is_none() {
                notes.push(Note::OnItsOwn {
                    block: block.key.into(),
                });
            }
            let opened = !old.kind.requires_parent() && old.provenance.parent.is_some();
            self.report.opened_from += usize::from(opened);
        }
        self.report.notes.extend(notes);
    }
}

/// What became of the tabs of a session, and of what was in them twice.
fn tabs_read(org: &Org, old: &Session, tabs: &BTreeMap<TabKey, &Tab>, notes: &mut Vec<Note>) {
    let layout = old.arrangement.and_then(|key| org.arrangement(&key));
    let groups = layout.map_or(&[][..], |layout| &layout.groups);
    let mut spots: BTreeMap<ResourceKey, usize> = BTreeMap::new();
    for group in groups {
        let tab = tab_key(old.key, group.id);
        match tabs.get(&tab) {
            None => notes.push(Note::EmptyTab {
                tab: tab.into(),
                session: old.key.into(),
            }),
            Some(new) if new.name != group.name => notes.push(Note::Renamed {
                record: Record::Tab(tab).into(),
                name: new.name.clone(),
            }),
            Some(_) => {}
        }
        let leaves = group.tree.leaves().into_iter();
        for shown in leaves.flat_map(EntryRef::slot_entries) {
            if let Some(key) = shown.resource() {
                *spots.entry(key).or_default() += 1;
            }
        }
    }
    let twice = spots.into_iter().filter(|(_, spots)| *spots > 1);
    notes.extend(twice.map(|(key, spots)| Note::OnlyFirstSpot {
        block: block_key(key).into(),
        spots,
    }));
}

fn moved(old: &Resource, new: &Block) -> Option<Note> {
    (old.session != new.session).then(|| Note::MovedToParent {
        block: new.key.into(),
        from: old.session.into(),
        to: new.session.into(),
    })
}

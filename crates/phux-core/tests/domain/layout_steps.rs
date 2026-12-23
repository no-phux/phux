//! The random steps that reach what a layout can hold: several named and
//! locked tabs, stacks, panes on other hosts, bound children, and creates
//! that place what they make.

use phux_core::resource::DocumentLaunch;
use phux_core::{
    ArrangementOwner, CreatePlacement, EntryRef, EntryTarget, Group, LaunchSpec, LayoutNode,
    NewResource, Op, ResourceKey, Revision, SessionKey, SplitDir,
};
use proptest::prelude::*;

use crate::invariants::{World, pick};
use crate::oracle::{entries, groups};
use crate::support::{INSTANCE, job, shell};

#[derive(Debug, Clone)]
pub enum LayoutStep {
    /// Lock or unlock one tab.
    Lock { s: usize, g: usize, locked: bool },
    /// End a session and everything in it.
    Kill { s: usize },
    /// Bind a document to a resource, in the resource's session.
    Child { r: usize },
    /// Create a pane in a new tab, or beside an existing entry.
    Placed {
        s: usize,
        beside: Option<usize>,
        retain: bool,
    },
    /// Write a whole layout of the session's members in order.
    Tabs { s: usize, tabs: Vec<TabStep> },
}

#[derive(Debug, Clone)]
pub struct TabStep {
    /// Group ids repeat between writes, so a lock carries over.
    pub id: u8,
    pub name: Option<u8>,
    /// Members per slot: more than one is a stack.
    pub slots: Vec<u8>,
    /// Whether the tab also shows a pane on another host.
    pub remote: bool,
}

pub fn layout_step() -> impl Strategy<Value = LayoutStep> {
    let i = any::<usize>;
    let tab = (
        0..4_u8,
        proptest::option::of(0..3_u8),
        proptest::collection::vec(1..3_u8, 0..3),
        proptest::bool::weighted(0.2),
    )
        .prop_map(|(id, name, slots, remote)| TabStep {
            id,
            name,
            slots,
            remote,
        });
    prop_oneof![
        3 => (i(), i(), proptest::bool::weighted(0.8))
            .prop_map(|(s, g, locked)| LayoutStep::Lock { s, g, locked }),
        1 => i().prop_map(|s| LayoutStep::Kill { s }),
        2 => i().prop_map(|r| LayoutStep::Child { r }),
        3 => (i(), proptest::option::of(i()), any::<bool>())
            .prop_map(|(s, beside, retain)| LayoutStep::Placed { s, beside, retain }),
        3 => (i(), proptest::collection::vec(tab, 0..4))
            .prop_map(|(s, tabs)| LayoutStep::Tabs { s, tabs }),
    ]
}

/// A document bound to `parent`, as a producer in that pane opens one.
pub fn document(parent: ResourceKey) -> NewResource {
    let launch = LaunchSpec::Document(DocumentLaunch {
        content_type: "text/markdown".to_owned(),
    });
    NewResource {
        parent: Some(parent),
        ..NewResource::child(launch, None)
    }
}

impl World {
    pub fn layout_op(&mut self, step: &LayoutStep) -> Option<Op> {
        let session = |world: &Self, s: usize| pick(&world.sessions(), s);
        match step {
            LayoutStep::Lock { s, g, locked } => {
                let s = session(self, *s)?;
                let group = pick(&self.group_ids(s), *g)?;
                Some(Op::ArrangementLock {
                    owner: ArrangementOwner::Session(s),
                    group,
                    locked: *locked,
                })
            }
            LayoutStep::Kill { s } => Some(Op::SessionKill {
                session: session(self, *s)?,
            }),
            LayoutStep::Child { r } => {
                let parent = pick(&self.resources(), *r)?;
                Some(Op::ResourceCreate {
                    session: Some(self.h.resource(parent).session),
                    resource: document(parent),
                    placement: None,
                })
            }
            LayoutStep::Placed { s, beside, retain } => {
                let s = session(self, *s)?;
                let placement = match beside {
                    None => CreatePlacement::NewGroup,
                    Some(at) => self.beside(s, *at)?,
                };
                Some(Op::ResourceCreate {
                    session: Some(s),
                    resource: if *retain { job() } else { shell() },
                    placement: Some(placement),
                })
            }
            LayoutStep::Tabs { s, tabs } => {
                let s = session(self, *s)?;
                Some(self.write_tabs(s, tabs))
            }
        }
    }

    fn group_ids(&self, s: SessionKey) -> Vec<[u8; 16]> {
        let org = self.h.reg.org();
        groups(org, org.session(&s)).iter().map(|g| g.id).collect()
    }

    /// A placement beside any member entry of `s`, stacked ones included.
    fn beside(&self, s: SessionKey, at: usize) -> Option<CreatePlacement> {
        let org = self.h.reg.org();
        let shown: Vec<_> = groups(org, org.session(&s))
            .iter()
            .flat_map(entries)
            .filter_map(|e| Some((e.entry, e.resource()?)))
            .collect();
        let (entry, resource) = pick(&shown, at)?;
        Some(CreatePlacement::Beside {
            entry,
            resource,
            instance: INSTANCE,
            activation: self.activation(resource),
            dir: SplitDir::Horizontal,
            ratio: 0.4,
        })
    }

    /// Replace the layout of `s`, giving each slot the next members that
    /// have no place yet.
    fn write_tabs(&mut self, s: SessionKey, tabs: &[TabStep]) -> Op {
        let session = self.h.session(s);
        let mut members = session.members.iter().copied();
        let mut written: Vec<Group> = Vec::new();
        for tab in tabs {
            let id = [tab.id; 16];
            if written.iter().any(|g| g.id == id) {
                continue;
            }
            let mut slots: Vec<EntryRef> = Vec::new();
            for size in &tab.slots {
                let strip: Vec<_> = members
                    .by_ref()
                    .take(usize::from(*size))
                    .map(|r| EntryRef::member(self.entry_id(), r))
                    .collect();
                slots.extend(EntryRef::from_strip(strip, 0));
            }
            if tab.remote {
                let target = EntryTarget::Satellite {
                    host: "box".to_owned(),
                    id: 7,
                };
                slots.push(EntryRef::new(self.entry_id(), target));
            }
            if let Some(tree) = split_evenly(slots) {
                written.push(Group {
                    id,
                    name: tab.name.map(|n| format!("t{n}")),
                    tree,
                    locked: false,
                });
            }
        }
        Op::ArrangementReplace {
            owner: ArrangementOwner::Session(s),
            expected: session
                .arrangement
                .and_then(|k| self.h.reg.org().arrangement(&k))
                .map_or(Revision::ZERO, |a| a.revision),
            groups: written,
            slot_tabs: true,
        }
    }
}

/// `slots` side by side; `None` for none.
pub fn split_evenly(slots: Vec<EntryRef>) -> Option<LayoutNode<EntryRef>> {
    slots
        .into_iter()
        .map(LayoutNode::Leaf)
        .reduce(|left, right| LayoutNode::Split {
            dir: SplitDir::Vertical,
            ratio: 0.5,
            left: Box::new(left),
            right: Box::new(right),
        })
}

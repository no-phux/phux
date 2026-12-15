//! [`Desk::addressable`] built once per change, not once per call.
//!
//! The window asks for the list several times a view build (the sidebar,
//! its outline, the tabs, the palette) and the view builds every frame a
//! terminal streams. Building it names every resource of the server, so
//! with a fleet each streamed frame paid for the fleet several times over.
//!
//! Two layers, each keyed on exactly what it is built from, so neither can
//! go stale: the topology's list ([`super::list`]) is kept beside the
//! topology it was built from and reused while the window's topology is
//! equal to it; the window's own filter over that list is reused while
//! every entry's [`Kept`] verdict is the one it was built with.
//!
//! What that saves is the build and the clone of every entry, not the
//! walk: each call still compares the topology and works out every
//! verdict, so a call stays linear in the fleet (about 0.1 ms at 1024
//! terminals in the crowd budget, `grid/budget/crowd.rs`). Keying the
//! layers on change counters instead would make a call constant, at the
//! cost of every writer of the topology, the popup, the quick terminal,
//! the closed tabs and the documents having to bump one.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use phux_client_runtime::control::{OrganizationReplica, Topology};

use super::{Addressable, list};
use crate::desk::Desk;

/// The last list each layer built, and what from.
#[derive(Debug, Default)]
pub(crate) struct Memo {
    listed: RefCell<Option<(Topology, Rc<[Addressable]>)>>,
    shown: RefCell<Option<Shown>>,
}

#[derive(Debug)]
struct Shown {
    /// The topology's list the window filtered.
    from: Rc<[Addressable]>,
    verdicts: Vec<Kept>,
    list: Rc<[Addressable]>,
}

/// What the window makes of one entry of the topology's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Kept {
    Gone,
    /// As listed: a terminal.
    Listed,
    /// A document or conversation, including any live title in the cache key.
    Document {
        label: Option<String>,
        session: Option<String>,
        mirror: &'static str,
    },
}

impl Memo {
    /// The topology's list, built again only when `topology` changed.
    fn listed(&self, topology: &Topology) -> Rc<[Addressable]> {
        let mut listed = self.listed.borrow_mut();
        if let Some((from, list)) = listed.as_ref()
            && from == topology
        {
            return Rc::clone(list);
        }
        let list: Rc<[Addressable]> = list(topology).into();
        *listed = Some((topology.clone(), Rc::clone(&list)));
        list
    }
}

impl Desk {
    /// What this window can show: every terminal, and each document it
    /// holds a mirror for, named and placed as its organization record
    /// says. A local resource in no session it can name is left out, since
    /// showing it would attach a session called "".
    ///
    /// Shared, and built again only when what it is built from changed
    /// ([`crate::perf::ADDRESSABLE_BUILDS`] counts the builds).
    pub fn addressable(&self) -> Rc<[Addressable]> {
        let Some(topology) = &self.connection.topology else {
            return Rc::from([]);
        };
        let memo = &self.connection.resources.addressable;
        let from = memo.listed(topology);
        let org = OnceCell::new();
        let verdicts: Vec<Kept> = from.iter().map(|r| self.kept(r, &org)).collect();
        let mut shown = memo.shown.borrow_mut();
        if let Some(last) = shown.as_ref()
            && Rc::ptr_eq(&last.from, &from)
            && last.verdicts == verdicts
        {
            return Rc::clone(&last.list);
        }
        crate::perf::ADDRESSABLE_BUILDS.add(1);
        let list: Rc<[Addressable]> = (from.iter().zip(&verdicts))
            .filter_map(|(r, kept)| apply(r, kept))
            .collect();
        *shown = Some(Shown {
            from,
            verdicts,
            list: Rc::clone(&list),
        });
        list
    }

    /// What the window makes of `r`. `org` is the organization replica,
    /// fetched only for a document that needs its session named.
    pub(super) fn kept(
        &self,
        r: &Addressable,
        org: &OnceCell<Option<OrganizationReplica>>,
    ) -> Kept {
        if !self.shows_resource(r) {
            return Kept::Gone;
        }
        if let Some(agent) = &r.agent {
            // Listed only while a feature draws it in this window.
            return match crate::features::draws(self, &r.id) {
                Some(mirror) if !r.session.is_empty() => Kept::Document {
                    label: agent
                        .native_id
                        .as_deref()
                        .filter(|_| r.label == super::kind_name(r.kind))
                        .and_then(|native| crate::features::agent_title(self, native)),
                    session: None,
                    mirror,
                },
                _ => Kept::Gone,
            };
        }
        if r.kind.is_terminal() {
            return if r.session.is_empty() {
                Kept::Gone
            } else {
                Kept::Listed
            };
        }
        let Some(document) = self.connection.resources.entries.get(&r.id) else {
            return Kept::Gone;
        };
        let record = &document.record;
        let label = (record.name.as_ref()).filter(|n| !n.trim().is_empty());
        let session = if r.session.is_empty() {
            let org = org.get_or_init(|| {
                (self.connection.client.as_ref()).map(|client| client.organization())
            });
            let named = org.as_ref().and_then(|o| o.session(&record.session));
            let Some(named) = named.filter(|s| !s.name.is_empty()) else {
                return Kept::Gone;
            };
            Some(named.name.clone())
        } else {
            None
        };
        Kept::Document {
            label: label.cloned(),
            session,
            mirror: self.mirror_label(&r.id),
        }
    }

    /// Whether `r` is a place to go in this window at all: a popup's
    /// terminal is its box's and the quick terminal's the panel's, and a
    /// closed tab's wait out their grace unlisted.
    fn shows_resource(&self, r: &Addressable) -> bool {
        self.connection.popup.terminal() != Some(&r.id)
            && !self.recently_closed(&r.id)
            && !(self.quick.is_none() && crate::desk::quick::hidden(&r.session))
    }
}

/// `r` as the window shows it, or `None` when it doesn't.
pub(super) fn apply(r: &Addressable, kept: &Kept) -> Option<Addressable> {
    let mut r = r.clone();
    match kept {
        Kept::Gone => return None,
        Kept::Listed => {}
        Kept::Document {
            label,
            session,
            mirror,
        } => {
            if let Some(label) = label {
                r.label.clone_from(label);
            }
            if let Some(session) = session {
                r.session.clone_from(session);
            }
            r.mirror = mirror;
        }
    }
    Some(r)
}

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
//! every entry's [`Verdict`] is the one it was built with.
//!
//! What that saves is the build and the clone of every entry, not the
//! walk: each call still compares the topology and works out every
//! verdict, so a call stays linear in the fleet (about 0.1 ms at 1024
//! terminals in the crowd budget, `grid/budget/crowd.rs`). Keying the
//! layers on change counters instead would make a call constant, at the
//! cost of every writer of the topology, the popup, the quick terminal,
//! the closed tabs and the documents having to bump one.

use std::borrow::Cow;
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
    verdicts: Vec<Verdict<'static>>,
    list: Rc<[Addressable]>,
}

/// What the window makes of one entry of the topology's list. Borrowed
/// while checked against the cache; owned in the cache and when applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict<'a> {
    Gone,
    /// As listed: a terminal.
    Listed,
    /// A document or conversation, including any live title in the cache key.
    Document {
        label: Option<Cow<'a, str>>,
        session: Option<Cow<'a, str>>,
        mirror: &'static str,
    },
}

impl Verdict<'_> {
    fn into_owned(self) -> Verdict<'static> {
        match self {
            Self::Gone => Verdict::Gone,
            Self::Listed => Verdict::Listed,
            Self::Document {
                label,
                session,
                mirror,
            } => Verdict::Document {
                label: label.map(|label| Cow::Owned(label.into_owned())),
                session: session.map(|session| Cow::Owned(session.into_owned())),
                mirror,
            },
        }
    }

    /// `r` as the window shows it, or `None` when it doesn't.
    pub(super) fn apply(self, mut r: Addressable) -> Option<Addressable> {
        match self {
            Self::Gone => None,
            Self::Listed => Some(r),
            Self::Document {
                label,
                session,
                mirror,
            } => {
                if let Some(label) = label {
                    r.label = label.into_owned();
                }
                if let Some(session) = session {
                    r.session = session.into_owned();
                }
                r.mirror = mirror;
                Some(r)
            }
        }
    }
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
    /// (`crate::perf::ADDRESSABLE_BUILDS` counts the builds).
    pub fn addressable(&self) -> Rc<[Addressable]> {
        let Some(topology) = &self.connection.topology else {
            return Rc::from([]);
        };
        let memo = &self.connection.resources.addressable;
        let from = memo.listed(topology);
        let org = OnceCell::new();
        // Take the last build out so no cell borrow spans feature queries.
        let previous = memo.shown.borrow_mut().take();
        if let Some(last) = previous.as_ref()
            && Rc::ptr_eq(&last.from, &from)
            && last.verdicts.len() == from.len()
            && from
                .iter()
                .zip(&last.verdicts)
                .all(|(r, kept)| self.verdict(r, &org) == *kept)
        {
            let list = Rc::clone(&last.list);
            *memo.shown.borrow_mut() = previous;
            return list;
        }
        crate::perf::ADDRESSABLE_BUILDS.add(1);
        let mut verdicts = Vec::with_capacity(from.len());
        let mut list = Vec::with_capacity(from.len());
        for r in from.iter() {
            let verdict = self.verdict(r, &org).into_owned();
            let row = if matches!(&verdict, Verdict::Gone) {
                None
            } else {
                verdict.clone().apply(r.clone())
            };
            if let Some(row) = row {
                list.push(row);
            }
            verdicts.push(verdict);
        }
        let list: Rc<[Addressable]> = list.into();
        *memo.shown.borrow_mut() = Some(Shown {
            from,
            verdicts,
            list: Rc::clone(&list),
        });
        list
    }

    /// What the window makes of `r`. `org` is the organization replica,
    /// fetched only for a document that needs its session named.
    pub(super) fn verdict<'a>(
        &'a self,
        r: &Addressable,
        org: &'a OnceCell<Option<OrganizationReplica>>,
    ) -> Verdict<'a> {
        if !self.shows_resource(&r.id, &r.session) {
            return Verdict::Gone;
        }
        if let Some(agent) = &r.agent {
            // Listed only while a feature draws it in this window.
            return match crate::features::draws(self, &r.id) {
                Some(mirror) if !r.session.is_empty() => Verdict::Document {
                    label: agent
                        .native_id
                        .as_deref()
                        .filter(|_| r.label == super::kind_name(r.kind))
                        .and_then(|native| crate::features::agent_title(self, native))
                        .map(Cow::Borrowed),
                    session: None,
                    mirror,
                },
                _ => Verdict::Gone,
            };
        }
        if r.kind.is_terminal() {
            return if r.session.is_empty() {
                Verdict::Gone
            } else {
                Verdict::Listed
            };
        }
        let Some(document) = self.connection.resources.entries.get(&r.id) else {
            return Verdict::Gone;
        };
        let record = &document.record;
        let label = (record.name.as_deref()).filter(|n| !n.trim().is_empty());
        let session = if r.session.is_empty() {
            let org = org.get_or_init(|| {
                (self.connection.client.as_ref()).map(|client| client.organization())
            });
            let named = org.as_ref().and_then(|o| o.session(&record.session));
            let Some(named) = named.filter(|s| !s.name.is_empty()) else {
                return Verdict::Gone;
            };
            Some(Cow::Borrowed(named.name.as_str()))
        } else {
            None
        };
        Verdict::Document {
            label: label.map(Cow::Borrowed),
            session,
            mirror: self.mirror_label(&r.id),
        }
    }

    /// Whether `r` is a place to go in this window at all: a popup's
    /// terminal is its box's and the quick terminal's the panel's, and a
    /// closed tab's wait out their grace unlisted.
    pub(crate) fn shows_resource(
        &self,
        id: &phux_protocol::ids::ResourceId,
        session: &str,
    ) -> bool {
        self.connection.popup.terminal() != Some(id)
            && !self.recently_closed(id)
            && !(self.quick.is_none() && crate::desk::quick::hidden(session))
    }
}

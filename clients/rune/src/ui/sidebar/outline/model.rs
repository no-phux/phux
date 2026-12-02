//! The window's work as the outline engine's flat facts: each machine,
//! each session on it and each row, with what each stands for so the
//! painter can draw and act on it.

use std::collections::HashMap;

use phux_client_runtime::control::{SessionDescriptor, Topology};
use phux_client_runtime::outline::{self, Host, Input, Kind, Leaf, Node, Selected, Session, State};
use phux_client_runtime::project_groups::GroupRow;
use phux_protocol::ids::{ResourceId, ResourceKind};

use super::super::items::items;
use crate::addressable::{Addressable, Program};
use crate::desk::Desk;
use crate::machines::{Glance, LOCAL};
use crate::ui::item::Item;
use crate::ui::state_marks::{Counts, state_of};

/// Where a session came from, so it draws and acts as its kind.
pub(super) enum Source<'a> {
    Local(&'a SessionDescriptor),
    Satellite,
    /// Another machine's session, known by its listing only. `machine` is
    /// how the window reaches it (`None` is this computer).
    Glance {
        machine: Option<String>,
        glance: &'a Glance,
        dial: bool,
    },
}

/// What a row is.
pub(super) enum Unit<'a> {
    Local(Item<'a>),
    Satellite(Satellite<'a>),
}

impl Unit<'_> {
    /// Whether the row holds the pane the window shows.
    pub(super) fn shown(&self, desk: &Desk) -> bool {
        match self {
            Unit::Local(item) => item.shown(desk),
            Unit::Satellite(satellite) => desk.shown_resource() == Some(satellite.id),
        }
    }
}

/// A pane of a session on another machine, which a hub relays: known by
/// its id, its label and its kind, not by this window's own listing.
pub(in crate::ui::sidebar) struct Satellite<'a> {
    pub(in crate::ui::sidebar) id: &'a ResourceId,
    label: String,
    kind: ResourceKind,
}

impl Satellite<'_> {
    /// The pane as this window can show it, on machine `host`.
    pub(in crate::ui::sidebar) fn resource(&self, desk: &Desk, host: &str) -> Addressable {
        Addressable {
            id: self.id.clone(),
            label: self.label.clone(),
            session_id: 0,
            session: host.to_owned(),
            kind: self.kind,
            mirror: desk.mirror_label(self.id),
            parent: None,
            program: (desk.connection.topology.as_ref())
                .and_then(|t| t.pane(self.id))
                .map(Program::of),
        }
    }
}

/// What a machine's heading says beyond its name.
pub(super) enum Listing {
    Here,
    Live,
    Listed(Result<usize, String>),
    Unlisted,
}

/// The window's work as flat facts, and what each fact stands for.
pub(in crate::ui::sidebar) struct Model<'a> {
    pub(super) hosts: Vec<Host>,
    pub(super) listings: Vec<Listing>,
    pub(super) sessions: Vec<Session>,
    pub(super) sources: Vec<Source<'a>>,
    pub(super) leaves: Vec<Leaf>,
    pub(super) units: Vec<Unit<'a>>,
    /// Marks that need you, by local session id.
    pub(in crate::ui::sidebar) counts: HashMap<u32, Counts>,
}

fn kind_of(kind: ResourceKind) -> Kind {
    match kind {
        ResourceKind::Document => Kind::Document,
        ResourceKind::AccessibilityTree => Kind::Tree,
        ResourceKind::PixelSurface => Kind::Surface,
        _ => Kind::Terminal,
    }
}

fn state(mark: crate::activity::Mark) -> State {
    use phux_design::State as Ladder;
    if mark.needs_you() {
        return State::NeedsYou;
    }
    match state_of(mark) {
        Ladder::Working => State::Working,
        Ladder::DoneSeen | Ladder::Ended => State::Done,
        _ => State::Idle,
    }
}

impl<'a> Model<'a> {
    pub(in crate::ui::sidebar) fn new(desk: &'a Desk, all: &'a [Addressable]) -> Self {
        let mut model = Model {
            hosts: Vec::new(),
            listings: Vec::new(),
            sessions: Vec::new(),
            sources: Vec::new(),
            leaves: Vec::new(),
            units: Vec::new(),
            counts: HashMap::new(),
        };
        let here = model.host(desk.machines.label(), true, Listing::Here);
        if let Some(topology) = desk.connection.topology.as_ref() {
            model.counts = counts_by_session(desk, topology);
            model.local(desk, all, here);
            model.satellites(desk, topology);
        }
        model.glances(desk);
        model
    }

    fn host(&mut self, name: &str, here: bool, listing: Listing) -> usize {
        if let Some(at) = self.hosts.iter().position(|h| h.name == name) {
            return at;
        }
        let served = matches!(listing, Listing::Here | Listing::Live);
        self.hosts.push(Host {
            name: name.to_owned(),
            here,
            served,
        });
        self.listings.push(listing);
        self.hosts.len() - 1
    }

    fn local(&mut self, desk: &'a Desk, all: &'a [Addressable], here: usize) {
        let ordered = desk.ordered_sessions();
        let rows: Vec<GroupRow<'_>> = ordered
            .iter()
            .map(|s| GroupRow {
                project: s.project.as_ref(),
                link: s.project_link.as_deref(),
                label: None,
                needs_you: self.counts.get(&s.id).map_or(0, |c| c.waiting()),
            })
            .collect();
        let projects = outline::projects(&rows);
        let mut by_session: HashMap<u32, Vec<&Addressable>> = HashMap::new();
        for resource in all {
            by_session
                .entry(resource.session_id)
                .or_default()
                .push(resource);
        }
        for (session, (project, linked)) in ordered.into_iter().zip(projects) {
            let index = self.sessions.len();
            self.sessions.push(Session {
                host: here,
                key: session
                    .key
                    .map_or_else(|| session.id.to_string(), |k| k.to_string()),
                name: session.name.clone(),
                project,
                linked,
                recent: session.touched.unwrap_or(0),
            });
            self.sources.push(Source::Local(session));
            let rows = by_session.get(&session.id).map_or(&[][..], Vec::as_slice);
            let tabs = desk.connection.tabs.by_session.get(&session.id);
            for item in items(tabs.map_or(&[][..], Vec::as_slice), rows) {
                self.leaves.push(Leaf {
                    session: index,
                    state: state(item.mark(&desk.activities)),
                    kind: kind_of(item.lead(&desk.activities).kind),
                });
                self.units.push(Unit::Local(item));
            }
        }
    }

    fn satellites(&mut self, desk: &Desk, topology: &'a Topology) {
        for session in &topology.satellite_sessions {
            let host = self.host(&session.host, false, Listing::Live);
            let index = self.sessions.len();
            self.sessions.push(Session {
                host,
                key: session.name.clone(),
                name: session.name.clone(),
                project: None,
                linked: false,
                recent: 0,
            });
            self.sources.push(Source::Satellite);
            let terminals = (session.members.iter())
                .filter(|id| topology.pane(id).is_some())
                .map(|id| {
                    let label = topology
                        .pane(id)
                        .map_or_else(|| id.to_string(), crate::palette::pane_label);
                    (id, label, ResourceKind::Terminal)
                });
            let mirrors = (topology.documents.iter())
                .filter(|doc| {
                    session.members.contains(&doc.id)
                        || doc
                            .parent
                            .as_ref()
                            .is_some_and(|p| session.members.contains(p))
                })
                .map(|doc| {
                    let label = doc.name.clone().unwrap_or_else(|| "Mirror".to_owned());
                    (&doc.id, label, doc.kind)
                });
            for (id, label, kind) in terminals.chain(mirrors) {
                self.leaves.push(Leaf {
                    session: index,
                    state: state(desk.activities.mark(id)),
                    kind: kind_of(kind),
                });
                self.units
                    .push(Unit::Satellite(Satellite { id, label, kind }));
            }
        }
    }

    /// Every machine but this window's, with what its listing holds. A
    /// machine a hub already relays live is not listed twice.
    fn glances(&mut self, desk: &'a Desk) {
        let machines = &desk.machines;
        let current = machines.current.as_ref();
        let this = current.is_some().then_some((None, LOCAL, true));
        let others = (machines.hosts.iter())
            .filter(|h| Some(&h.name) != current)
            .map(|h| {
                (
                    Some(h.name.clone()),
                    h.name.as_str(),
                    !h.ssh_only && !h.paused,
                )
            });
        for (machine, label, dial) in this.into_iter().chain(others) {
            if self.hosts.iter().any(|h| h.name == label) {
                continue;
            }
            let listing = match machines.glances.get(&machine) {
                Some(Ok(sessions)) => Listing::Listed(Ok(sessions.len())),
                Some(Err(error)) => Listing::Listed(Err(error.clone())),
                None => Listing::Unlisted,
            };
            let host = self.host(label, false, listing);
            let Some(Ok(sessions)) = machines.glances.get(&machine) else {
                continue;
            };
            for glance in sessions {
                self.sessions.push(Session {
                    host,
                    key: glance.name.clone(),
                    name: glance.name.clone(),
                    project: None,
                    linked: false,
                    recent: 0,
                });
                self.sources.push(Source::Glance {
                    machine: machine.clone(),
                    glance,
                    dial,
                });
            }
        }
    }

    /// What the window shows, as the engine's index.
    fn selected(&self, desk: &Desk) -> Option<Selected> {
        let leaf = self.units.iter().position(|unit| unit.shown(desk));
        if let Some(leaf) = leaf {
            return Some(Selected::Leaf(leaf));
        }
        let name = desk.selected_session_name()?;
        self.sources
            .iter()
            .position(|s| matches!(s, Source::Local(d) if d.name == name))
            .map(Selected::Session)
    }

    pub(in crate::ui::sidebar) fn outline(&self, desk: &Desk) -> Vec<Node> {
        let fold = |path: &str| desk.views.fold(path);
        outline::outline(&Input {
            spec: &desk.views.spec,
            hosts: &self.hosts,
            sessions: &self.sessions,
            leaves: &self.leaves,
            folded: &fold,
            selected: self.selected(desk),
        })
    }
}

/// Marks that need you, by session: one pass, for every header and the button.
fn counts_by_session(desk: &Desk, topology: &Topology) -> HashMap<u32, Counts> {
    let mut counts: HashMap<u32, Counts> = HashMap::new();
    for pane in &topology.panes {
        let mark = desk.activities.mark(&pane.terminal_id);
        if mark.needs_you() {
            counts.entry(pane.session_id).or_default().add(mark);
        }
    }
    counts
}

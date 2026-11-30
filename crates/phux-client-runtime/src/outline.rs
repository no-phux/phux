//! The sidebar's outline: the work on every machine, nested the way a
//! [`ViewSpec`] says.
//!
//! One pure function from flat facts (machines, sessions,
//! rows) to a tree of groups and rows, so how a client organizes its list is
//! configuration, never a code change: the levels, which machines, which
//! rows, their order and what starts folded are all the view's.
//!
//! A client describes what it has: each machine ([`Host`]), each session on
//! it ([`Session`], with no rows when only a count is known, as for another
//! machine's glance), and each row ([`Leaf`]: one tab, or one resource no tab
//! holds). [`outline`] returns [`Node`]s that reference those by index; the
//! client draws them. Group paths are stable strings, so a client keeps fold
//! choices by path and they survive regrouping by the same levels.

use std::collections::HashMap;

pub use phux_config_core::views::{Density, HostScope, Kind, Level, Order, Show, ViewSpec};

use crate::project_groups::{Block, GroupRow, group_rows};

/// A machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// Its name, as the registry and its colour know it.
    pub name: String,
    /// The machine this window is on.
    pub here: bool,
    /// Its sessions arrive over this window's own connection: this machine,
    /// or a satellite its hub relays live. A served machine counts as here
    /// for [`HostScope::Here`] and never starts folded.
    pub served: bool,
}

/// A session's project, as [`projects`] works it out.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Project {
    /// The grouping key.
    pub key: String,
    /// The name its header shows.
    pub name: String,
}

/// A session, on one of the hosts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Index into the hosts.
    pub host: usize,
    /// Stable within its host: a fold path is built from it.
    pub key: String,
    /// The name it shows.
    pub name: String,
    /// Its project, when it shares one with another session.
    pub project: Option<Project>,
    /// A linked worktree of its project.
    pub linked: bool,
    /// When it was last used; larger is more recent.
    pub recent: u64,
}

/// What a row is doing, loudest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum State {
    /// Blocked, asking, or finished and unseen.
    NeedsYou,
    /// Running.
    Working,
    /// Finished and seen.
    Done,
    /// Nothing going on.
    Idle,
}

impl State {
    /// The heading a state group shows.
    #[must_use]
    pub const fn heading(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Working => "Working",
            Self::Done => "Done",
            Self::Idle => "Idle",
        }
    }

    const fn key(self) -> &'static str {
        match self {
            Self::NeedsYou => "needs-you",
            Self::Working => "working",
            Self::Done => "done",
            Self::Idle => "idle",
        }
    }

    fn shown_by(self, show: Show) -> bool {
        match show {
            Show::All => true,
            Show::Active => matches!(self, Self::NeedsYou | Self::Working),
            Show::Attention => self == Self::NeedsYou,
        }
    }
}

/// One row: a tab, or a resource no tab holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaf {
    /// Index into the sessions.
    pub session: usize,
    /// Its loudest member's state.
    pub state: State,
    /// What it is.
    pub kind: Kind,
}

/// One step of the outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// A heading and what it holds.
    Group(Group),
    /// A row: index into the leaves.
    Leaf(usize),
    /// A session with no row to show for it, in a view that does not nest
    /// by session: an empty one, or one only counted (another machine's).
    Session(usize),
}

/// A heading over what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The level it groups at.
    pub level: Level,
    /// Stable across rebuilds: `level:key` steps joined by `/`.
    pub path: String,
    /// What the heading says.
    pub label: String,
    /// The host this group is, or sits under when it is a session.
    pub host: Option<usize>,
    /// The session this group is.
    pub session: Option<usize>,
    /// The project this group is.
    pub project: Option<Project>,
    /// The state this group is.
    pub state: Option<State>,
    /// The kind this group is.
    pub kind: Option<Kind>,
    /// Folded: [`Self::children`] is empty, the counts still count.
    pub folded: bool,
    /// The only group at its level among its siblings at the top: a lone
    /// machine has nothing to tell apart, so a client may skip its heading.
    pub lone: bool,
    /// A session with exactly one row, drawn as that row
    /// ([`ViewSpec::merge_single`]): the leaf index.
    pub merged: Option<usize>,
    /// Rows under it, folded or not.
    pub leaves: usize,
    /// Rows under it that need you.
    pub needs_you: usize,
    /// What it holds, unless folded or merged.
    pub children: Vec<Node>,
}

/// Everything [`outline`] reads.
#[allow(missing_debug_implementations, reason = "holds a closure")]
pub struct Input<'a> {
    /// The view.
    pub spec: &'a ViewSpec,
    /// Every machine.
    pub hosts: &'a [Host],
    /// In the arranged order; [`ViewSpec::order`] may reorder them.
    pub sessions: &'a [Session],
    /// In each session's own order.
    pub leaves: &'a [Leaf],
    /// A fold choice the person made for a path, over the view's.
    pub folded: &'a dyn Fn(&str) -> Option<bool>,
    /// What the window shows: its group starts open.
    pub selected: Option<Selected>,
}

/// What the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selected {
    /// A row.
    Leaf(usize),
    /// A session, none of whose rows is listed.
    Session(usize),
}

/// One step of a level's partition: a key's group, or a run of units
/// with no key at that level.
enum Slot {
    Group(String),
    Loose(Vec<Unit>),
}

/// Each key's label and units.
type Members = HashMap<String, (String, Vec<Unit>)>;

/// One unit to place: a row, or a session with no row.
#[derive(Clone, Copy)]
enum Unit {
    Leaf(usize),
    Session(usize),
}

struct Ctx<'a> {
    input: &'a Input<'a>,
    /// The session holding what the window shows.
    selected_session: Option<usize>,
}

impl Ctx<'_> {
    const fn session_of(&self, unit: Unit) -> usize {
        match unit {
            Unit::Leaf(leaf) => self.input.leaves[leaf].session,
            Unit::Session(session) => session,
        }
    }

    fn needs_you(&self, unit: Unit) -> bool {
        matches!(unit, Unit::Leaf(l) if self.input.leaves[l].state == State::NeedsYou)
    }

    fn selected(&self, unit: Unit) -> bool {
        match (unit, self.input.selected) {
            (Unit::Leaf(l), Some(Selected::Leaf(s))) => l == s,
            _ => self.selected_session == Some(self.session_of(unit)),
        }
    }

    /// The key and label `unit` has at `level`; `None` passes it through.
    fn key(&self, level: Level, unit: Unit) -> Option<(String, String)> {
        let input = self.input;
        let session = &input.sessions[self.session_of(unit)];
        match level {
            Level::Host => {
                let host = &input.hosts[session.host];
                Some((host.name.clone(), host.name.clone()))
            }
            Level::Project => session
                .project
                .as_ref()
                .map(|p| (p.key.clone(), p.name.clone())),
            Level::Session => Some((
                format!("{}#{}", input.hosts[session.host].name, session.key),
                session.name.clone(),
            )),
            Level::State => match unit {
                Unit::Leaf(l) => {
                    let state = input.leaves[l].state;
                    Some((state.key().to_owned(), state.heading().to_owned()))
                }
                Unit::Session(_) => None,
            },
            Level::Kind => match unit {
                Unit::Leaf(l) => {
                    let kind = input.leaves[l].kind;
                    Some((format!("{kind:?}").to_lowercase(), kind.plural().to_owned()))
                }
                Unit::Session(_) => None,
            },
        }
    }

    fn build(&self, units: &[Unit], levels: &[Level], parent: &str) -> Vec<Node> {
        let Some((&level, deeper)) = levels.split_first() else {
            return units.iter().map(|u| leaf_node(*u)).collect();
        };
        let (mut slots, mut groups) = self.partition(level, units);
        if level == Level::State {
            slots.sort_by_key(|slot| self.state_rank(slot, &groups));
        }
        let mut out = Vec::new();
        for slot in slots {
            match slot {
                Slot::Loose(loose) => out.extend(self.build(&loose, deeper, parent)),
                Slot::Group(key) => {
                    let (label, members) = groups.remove(&key).unwrap_or_default();
                    let group = self.group(level, &key, label, &members, deeper, parent);
                    out.push(Node::Group(group));
                }
            }
        }
        out
    }

    /// `units` at `level`, in first-appearance order: each key's group, and
    /// runs of units with no key there, which pass through to the deeper
    /// levels where they stand.
    fn partition(&self, level: Level, units: &[Unit]) -> (Vec<Slot>, Members) {
        let mut slots: Vec<Slot> = Vec::new();
        let mut groups: Members = HashMap::new();
        for &unit in units {
            let Some((key, label)) = self.key(level, unit) else {
                match slots.last_mut() {
                    Some(Slot::Loose(loose)) => loose.push(unit),
                    _ => slots.push(Slot::Loose(vec![unit])),
                }
                continue;
            };
            let entry = groups.entry(key.clone()).or_insert_with(|| {
                slots.push(Slot::Group(key));
                (label, Vec::new())
            });
            entry.1.push(unit);
        }
        (slots, groups)
    }

    /// Where a state group sorts: loudest first, keyless runs last.
    fn state_rank(&self, slot: &Slot, groups: &Members) -> u8 {
        let Slot::Group(key) = slot else {
            return u8::MAX;
        };
        let state = groups[key].1.first().and_then(|unit| match unit {
            Unit::Leaf(l) => Some(self.input.leaves[*l].state),
            Unit::Session(_) => None,
        });
        state.map_or(u8::MAX - 1, |s| s as u8)
    }

    fn group(
        &self,
        level: Level,
        key: &str,
        label: String,
        members: &[Unit],
        deeper: &[Level],
        parent: &str,
    ) -> Group {
        let input = self.input;
        let spec = input.spec;
        let path = if parent.is_empty() {
            format!("{}:{key}", level.as_str())
        } else {
            format!("{parent}/{}:{key}", level.as_str())
        };
        let first = members.first().map(|u| self.session_of(*u));
        let session = (level == Level::Session).then_some(first).flatten();
        let host = first.map(|s| input.sessions[s].host);
        let leaf_units: Vec<usize> = members
            .iter()
            .filter_map(|u| match u {
                Unit::Leaf(l) => Some(*l),
                Unit::Session(_) => None,
            })
            .collect();
        // What you look at starts open. A machine served over this window's
        // connection never folds: this one draws no heading to reopen it by.
        let served = level == Level::Host && host.is_some_and(|h| input.hosts[h].served);
        let holds_selected = members.iter().any(|u| self.selected(*u));
        let folded = !served
            && (input.folded)(&path)
                .unwrap_or_else(|| spec.fold.contains(&level) && !holds_selected);
        let merged = (level == Level::Session
            && spec.merge_single
            && members.len() == 1
            && leaf_units.len() == 1)
            .then(|| leaf_units[0]);
        let children = if folded || merged.is_some() {
            Vec::new()
        } else {
            // A session group holds only its rows; drop the row-less unit.
            let inner: Vec<Unit> = members
                .iter()
                .copied()
                .filter(|u| level != Level::Session || matches!(u, Unit::Leaf(_)))
                .collect();
            self.build(&inner, deeper, &path)
        };
        Group {
            level,
            path,
            label,
            host: (level == Level::Host || level == Level::Session)
                .then_some(host)
                .flatten(),
            session,
            project: (level == Level::Project)
                .then(|| first.and_then(|s| input.sessions[s].project.clone()))
                .flatten(),
            state: (level == Level::State)
                .then(|| leaf_units.first().map(|l| input.leaves[*l].state))
                .flatten(),
            kind: (level == Level::Kind)
                .then(|| leaf_units.first().map(|l| input.leaves[*l].kind))
                .flatten(),
            folded,
            lone: false,
            merged,
            leaves: leaf_units.len(),
            needs_you: members.iter().filter(|u| self.needs_you(**u)).count(),
            children,
        }
    }
}

const fn leaf_node(unit: Unit) -> Node {
    match unit {
        Unit::Leaf(l) => Node::Leaf(l),
        Unit::Session(s) => Node::Session(s),
    }
}

/// The outline of `input`, as its view nests it.
#[must_use]
pub fn outline(input: &Input<'_>) -> Vec<Node> {
    let spec = input.spec;
    let selected_session = match input.selected {
        Some(Selected::Leaf(l)) => input.leaves.get(l).map(|leaf| leaf.session),
        Some(Selected::Session(s)) => Some(s),
        None => None,
    };
    let ctx = Ctx {
        input,
        selected_session,
    };
    let host_kept = |host: usize| spec.hosts == HostScope::All || input.hosts[host].served;
    let leaf_kept = |leaf: &Leaf| {
        leaf.state.shown_by(spec.show) && (spec.kinds.is_empty() || spec.kinds.contains(&leaf.kind))
    };
    let mut by_session: Vec<Vec<usize>> = vec![Vec::new(); input.sessions.len()];
    let mut had_rows = vec![false; input.sessions.len()];
    for (index, leaf) in input.leaves.iter().enumerate() {
        let Some(rows) = by_session.get_mut(leaf.session) else {
            continue;
        };
        had_rows[leaf.session] = true;
        if leaf_kept(leaf) {
            rows.push(index);
        }
    }
    let mut order: Vec<usize> = (0..input.sessions.len())
        .filter(|&s| host_kept(input.sessions[s].host))
        .collect();
    let needs = |s: usize| {
        by_session[s]
            .iter()
            .filter(|&&l| input.leaves[l].state == State::NeedsYou)
            .count()
    };
    match spec.order {
        Order::Arranged => {}
        Order::Recent => order.sort_by_key(|&s| std::cmp::Reverse(input.sessions[s].recent)),
        Order::Name => order.sort_by(|&a, &b| {
            input.sessions[a]
                .name
                .to_lowercase()
                .cmp(&input.sessions[b].name.to_lowercase())
        }),
        Order::Attention => order.sort_by_key(|&s| std::cmp::Reverse(needs(s))),
    }
    // The machine here leads; other machines keep their listed order.
    order.sort_by_key(|&s| !input.hosts[input.sessions[s].host].here);
    let mut units = Vec::new();
    for s in order {
        let rows = &by_session[s];
        if !rows.is_empty() {
            units.extend(rows.iter().map(|&l| Unit::Leaf(l)));
        } else if !had_rows[s] && spec.show == Show::All {
            // A session with nothing to list stays reachable while the view
            // shows everything; one a filter emptied is dropped.
            units.push(Unit::Session(s));
        }
    }
    let mut nodes = ctx.build(&units, &spec.group, "");
    if spec.group.first() == Some(&Level::Host) {
        add_empty_hosts(input, &mut nodes, &host_kept);
    }
    mark_lone(&mut nodes);
    nodes
}

/// A machine with nothing listed yet still gets its group when the view
/// leads with machines, so it can be opened (and so listed).
fn add_empty_hosts(input: &Input<'_>, nodes: &mut Vec<Node>, kept: &dyn Fn(usize) -> bool) {
    for (index, host) in input.hosts.iter().enumerate() {
        let path = format!("{}:{}", Level::Host.as_str(), host.name);
        let drawn = nodes
            .iter()
            .any(|n| matches!(n, Node::Group(g) if g.path == path));
        if drawn || !kept(index) {
            continue;
        }
        let folded = !host.served
            && (input.folded)(&path).unwrap_or_else(|| input.spec.fold.contains(&Level::Host));
        nodes.push(Node::Group(Group {
            level: Level::Host,
            path,
            label: host.name.clone(),
            host: Some(index),
            session: None,
            project: None,
            state: None,
            kind: None,
            folded,
            lone: false,
            merged: None,
            leaves: 0,
            needs_you: 0,
            children: Vec::new(),
        }));
    }
}

/// A machine alone among the top-level groups is `lone`.
fn mark_lone(nodes: &mut [Node]) {
    let hosts = nodes
        .iter()
        .filter(|n| matches!(n, Node::Group(g) if g.level == Level::Host))
        .count();
    if hosts == 1 {
        for node in nodes {
            if let Node::Group(group) = node
                && group.level == Level::Host
            {
                group.lone = true;
            }
        }
    }
}

/// Each session's project, as the project rule groups them: a project
/// with one session is no group, so it gets `None`. `rows` follow the
/// sessions' order.
#[must_use]
pub fn projects(rows: &[GroupRow<'_>]) -> Vec<(Option<Project>, bool)> {
    let mut out = vec![(None, false); rows.len()];
    for block in group_rows(rows, 2) {
        if let Block::Project(project) = block {
            for member in &project.members {
                out[member.index] = (
                    Some(Project {
                        key: project.key.clone(),
                        name: project.name.clone(),
                    }),
                    member.linked,
                );
            }
        }
    }
    out
}

/// Every group path in `nodes`, folded or open, outermost first.
pub fn paths(nodes: &[Node], out: &mut Vec<String>) {
    for node in nodes {
        if let Node::Group(group) = node {
            out.push(group.path.clone());
            paths(&group.children, out);
        }
    }
}

#[cfg(test)]
mod tests;

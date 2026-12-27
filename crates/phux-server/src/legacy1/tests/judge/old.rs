//! What 1.x records mean, in plain words.
//!
//! Sources: docs/organization.md of 1.x ("Records, handles, and arrangements",
//! "Slot tabs"), and the plan's sections "Rules of `take`", "How `take`
//! reads an activation" and "How each record converts".

use std::collections::{BTreeMap, BTreeSet};

use phux_core::{
    Activation, EntryRef, EntryTarget, ExecState, ExitPolicy, LaunchSpec, LayoutNode, Org, Outcome,
    Resource, ResourceKind, SessionLifetime, SplitDir,
};

use super::limits;
use super::plain::{
    Area, Ending, Facts, Key, Pane, Place, Program, Run, Server, Session, Shown, State, Tab, What,
};

/// The four kinds that exist only under a terminal.
const fn is_child_kind(kind: ResourceKind) -> bool {
    match kind {
        ResourceKind::AgentSession
        | ResourceKind::AccessibilityTree
        | ResourceKind::PixelSurface
        | ResourceKind::Document => true,
        ResourceKind::Terminal | ResourceKind::Process => false,
    }
}

/// The terminal a pane lives and dies with. The same field also says where a
/// terminal was opened from, which ties nothing.
fn parent_of<'a>(org: &'a Org, pane: &Resource) -> Option<&'a Resource> {
    let named = pane
        .provenance
        .parent
        .filter(|_| is_child_kind(pane.kind))?;
    let parent = org.resource(&named)?;
    (parent.kind == ResourceKind::Terminal).then_some(parent)
}

/// A child is where its parent is.
fn session_of(org: &Org, pane: &Resource) -> Key {
    let home = parent_of(org, pane).map_or(pane.session, |parent| parent.session);
    *home.as_bytes()
}

/// A name without what can't be shown; none if nothing readable is left.
fn readable(name: Option<&str>) -> Option<String> {
    let kept: String = name?.chars().filter(|c| !c.is_control()).collect();
    (!kept.trim().is_empty()).then_some(kept)
}

/// Most bytes in a session's name.
const LONGEST: usize = 256;

/// A session has to have a name, and its own. A damaged one is what can be
/// read of it, or `unnamed`, and then the session's key, so that it is nobody
/// else's. The first part is cut, by whole letters, to leave room for that.
fn session_name(row: &phux_core::Session) -> String {
    let kept = readable(Some(&row.name));
    if kept.as_deref() == Some(row.name.as_str()) && row.name.len() <= LONGEST {
        return row.name.clone();
    }
    let kept = kept.unwrap_or_else(|| "unnamed".to_owned());
    let key = format!(" {}", row.key);
    let mut name = String::new();
    for letter in kept.chars() {
        if name.len() + letter.len_utf8() + key.len() > LONGEST {
            break;
        }
        name.push(letter);
    }
    name + &key
}

/// Reads layouts, and remembers which panes it has met: one listed twice is
/// where it was met first.
struct Layouts<'a> {
    org: &'a Org,
    met: BTreeSet<Key>,
}

impl Layouts<'_> {
    /// Whether an entry is shown where it stands.
    fn meets(&mut self, session: Key, entry: &EntryRef) -> Option<Shown> {
        let what = match &entry.target {
            EntryTarget::Satellite { host, id } => What::Remote(host.clone(), *id),
            EntryTarget::Member(key) => {
                let pane = self.org.resource(key)?;
                let here = session_of(self.org, pane) == session;
                // A job has no screen, whatever an old layout says.
                let has_screen = pane.kind != ResourceKind::Process;
                let first = here && has_screen && self.met.insert(*key.as_bytes());
                What::Pane(first.then(|| *key.as_bytes())?)
            }
        };
        let id = entry.entry;
        Some(Shown { what, id })
    }

    /// The entries of a slot in the order of its strip: the slot's own entry
    /// stands among the others where `shown_at` says, and is in front. When
    /// the front goes, the next in the strip takes its place, or the last.
    fn spot(&mut self, session: Key, slot: &EntryRef) -> Option<Area<f32>> {
        let mut order: Vec<&EntryRef> = slot.tabs.iter().collect();
        let own = usize::from(slot.shown_at).min(order.len());
        order.insert(own, slot);
        let mut strip = Vec::new();
        let mut front = 0;
        for (at, entry) in order.into_iter().enumerate() {
            if at == own {
                front = strip.len();
            }
            strip.extend(self.meets(session, entry));
        }
        let last = strip.len().checked_sub(1)?;
        let front = front.min(last);
        Some(Area::Spot { strip, front })
    }

    /// A side with nothing left gives its room to the other.
    fn area(&mut self, session: Key, node: &LayoutNode<EntryRef>) -> Option<Area<f32>> {
        let (dir, ratio, left, right) = match node {
            LayoutNode::Leaf(slot) => return self.spot(session, slot),
            LayoutNode::Split {
                dir,
                ratio,
                left,
                right,
            } => (dir, ratio, left, right),
        };
        let first = self.area(session, left);
        let second = self.area(session, right);
        match (first, second) {
            (Some(first), Some(second)) => Some(Area::Cut {
                // "Horizontal" is a row: a vertical bar between left and right.
                side_by_side: *dir == SplitDir::Horizontal,
                divider: *ratio,
                first: Box::new(first),
                second: Box::new(second),
            }),
            (one, other) => one.or(other),
        }
    }
}

pub(super) fn describe(org: &Org) -> Server<f32> {
    let mut layouts = Layouts {
        org,
        met: BTreeSet::new(),
    };
    let mut sessions = BTreeMap::new();
    for row in org.sessions() {
        let key = *row.key.as_bytes();
        let layout = row.arrangement.and_then(|key| org.arrangement(&key));
        let groups = layout.map_or(&[][..], |layout| &layout.groups);
        let tabs = groups.iter().filter_map(|group| {
            Some(Tab {
                id: group.id,
                name: readable(group.name.as_deref()),
                locked: group.locked,
                area: layouts.area(key, &group.tree)?,
            })
        });
        let tabs: Vec<_> = tabs.collect();
        let mut panes = org.resources();
        let keeps =
            |pane: &Resource| session_of(org, pane) == key && parent_of(org, pane).is_none();
        let kept = panes.any(keeps) || !remotes(&tabs).is_empty();
        let ends_when_empty = row.lifetime == SessionLifetime::Ephemeral;
        sessions.insert(
            key,
            Session {
                name: session_name(row),
                ends_when_empty,
                awaiting: row.awaiting_organization,
                attrs: row.attrs.clone(),
                tabs,
                may_be_gone: ends_when_empty && !kept,
            },
        );
    }
    let met = layouts.met;
    let panes = org.resources().map(|row| {
        let key = *row.key.as_bytes();
        (key, pane(org, row, met.contains(&key)))
    });
    Server {
        intake: *org.authority().intake_session().as_bytes(),
        panes: panes.collect(),
        sessions,
        guessed: Vec::new(),
        waiting: 0,
    }
}

fn remotes(tabs: &[Tab<f32>]) -> Vec<&Shown> {
    let all = tabs.iter().flat_map(|tab| tab.area.shown());
    all.filter(|shown| matches!(shown.what, What::Remote(..)))
        .collect()
}

fn pane(org: &Org, row: &Resource, in_tab: bool) -> Pane {
    let parent = parent_of(org, row).map(|parent| *parent.key.as_bytes());
    let job = row.kind == ResourceKind::Process;
    Pane {
        session: session_of(org, row),
        parent,
        runs_in: runs_in(row, parent),
        name: readable(row.name.as_deref()),
        program: program(row),
        kept: row.on_exit == ExitPolicy::Retain,
        facts: Facts {
            may_be_shown: !job,
            // One whose parent is gone goes on without.
            needs_parent: parent.is_some(),
            may_have_children: row.kind == ResourceKind::Terminal,
            may_run_again: true,
        },
        shown: match (in_tab, job) {
            (true, _) => Place::InTab,
            (false, true) => Place::NothingToShow,
            (false, false) => Place::NotPlaced,
        },
        run: row.activation.as_ref().map(run),
    }
}

/// An agent's conversation is had in its terminal. If it has none, whatever
/// 1.x named may still be said: it ties nothing. Of the other children nothing is written down, and it would be
/// true of them.
fn runs_in(row: &Resource, parent: Option<Key>) -> Vec<Option<Key>> {
    if parent.is_some() && row.kind == ResourceKind::AgentSession {
        return vec![parent];
    }
    let named = row.provenance.parent.filter(|_| is_child_kind(row.kind));
    vec![None, parent, named.map(|named| *named.as_bytes())]
}

fn program(row: &Resource) -> Program {
    match row.kind {
        ResourceKind::Terminal => match &row.launch {
            Some(LaunchSpec::Terminal(launch)) if !launch.argv.is_empty() => Program::Command,
            _ => Program::Shell,
        },
        ResourceKind::AgentSession => Program::Conversation,
        ResourceKind::AccessibilityTree | ResourceKind::PixelSurface => Program::App,
        ResourceKind::Document => Program::Document,
        ResourceKind::Process => Program::Job,
    }
}

/// The state decides, and what contradicts it is ignored.
fn run(row: &Activation) -> Run {
    let state = match row.state {
        ExecState::Starting => State::Starting,
        ExecState::Running => State::Running,
        ExecState::Stopping => State::Stopping,
        ExecState::Lost => State::Lost,
        ExecState::Completed | ExecState::Abandoned => State::Ended,
        ExecState::Failed => State::NeverStarted,
    };
    let ended = match row.state {
        ExecState::Completed => Some(ending(row.outcome)),
        ExecState::Abandoned => Some(Ending::NobodySaw),
        ExecState::Failed => Some(failure(row)),
        _ => None,
    };
    // A missing end is taken from the start.
    let at = row.ended.unwrap_or(row.started).as_millis();
    let process = row
        .host_proc
        .map(|proc| (proc.pid, proc.pgid, proc.start_raw, proc.boot_id));
    Run {
        // Zero names no run.
        number: row.id.get().max(1),
        state,
        at: ended.is_some().then_some(at),
        ended,
        process,
    }
}

fn ending(outcome: Option<Outcome>) -> Ending {
    let Some(Outcome::Exit(exit)) = outcome else {
        return Ending::NobodySaw;
    };
    let signal = exit.signal.map(Ending::Signal);
    let code = exit.status.map(Ending::Code);
    signal.or(code).unwrap_or(Ending::Unsaid)
}

/// A start that failed keeps its stage and error number. With none noted it
/// says `interrupted` when nobody saw it end, else `unknown`.
fn failure(row: &Activation) -> Ending {
    let stage = row.diagnostic.map(|noted| {
        let stage = serde_json::to_value(noted.stage).unwrap_or_default();
        stage.as_str().unwrap_or_default().to_owned()
    });
    let unseen = row.outcome == Some(Outcome::Unobserved);
    let without = if unseen { "interrupted" } else { "unknown" };
    let errno = row.diagnostic.and_then(|noted| noted.errno);
    Ending::NeverStarted(stage.unwrap_or_else(|| without.to_owned()), errno)
}

/// Whether what 1.x names as parents leads from a pane back to it.
fn goes_round(org: &Org, row: &Resource) -> bool {
    let mut at = row.provenance.parent;
    for _ in 0..=org.resources().count() {
        if at == Some(row.key) {
            return true;
        }
        at = at.and_then(|key| org.resource(&key)?.provenance.parent);
    }
    false
}

/// The rare things `org` holds, so that a run can tell it met each of them.
pub(super) fn rarities(org: &Org) -> Vec<&'static str> {
    let server = describe(org);
    let tabs = server.sessions.values().flat_map(|row| &row.tabs);
    let deepest = tabs.map(|tab| limits::levels(&tab.area)).max().unwrap_or(0);
    let children = org.resources().filter(|row| is_child_kind(row.kind));
    let children: Vec<_> = children.map(|row| (row, parent_of(org, row))).collect();
    let layouts = org.arrangements().flat_map(|layout| &layout.groups);
    let layouts: Vec<_> = layouts.collect();
    let slots = layouts.iter().flat_map(|group| group.tree.leaves());
    let shown: Vec<_> = slots.clone().flat_map(EntryRef::slot_entries).collect();
    let panes: Vec<_> = shown.iter().filter_map(|entry| entry.resource()).collect();
    let distinct: BTreeSet<_> = panes.iter().map(|key| *key.as_bytes()).collect();
    let mut ids: Vec<_> = layouts.iter().map(|group| group.id).collect();
    let groups = ids.len();
    ids.sort_unstable();
    ids.dedup();
    let kept: usize = server.sessions.values().map(|row| row.tabs.len()).sum();
    let is_job = |key: &phux_core::ResourceKey| {
        let row = org.resource(key);
        row.is_some_and(|row| row.kind == ResourceKind::Process)
    };
    let away = |(row, parent): &(&Resource, Option<&Resource>)| {
        parent.is_some_and(|parent| parent.session != row.session)
    };
    let runs: Vec<_> = org
        .resources()
        .filter_map(|row| row.activation.as_ref())
        .collect();
    let mut runs = runs.into_iter();
    let contradicts = |run: &Activation| {
        let over = matches!(run.state, ExecState::Completed | ExecState::Failed);
        over && (run.outcome.is_none() || run.ended.is_none())
    };
    let all = [
        ("a stack", slots.clone().any(|slot| !slot.tabs.is_empty())),
        ("a remote entry", shown.len() > panes.len()),
        ("a pane listed twice", panes.len() > distinct.len()),
        ("a tab with nothing of its own", kept < groups),
        ("one tab id in two sessions", ids.len() < groups),
        ("a job in a layout", panes.iter().any(is_job)),
        ("a child away from its parent", children.iter().any(away)),
        (
            "a child without its parent",
            children.iter().any(|(_, p)| p.is_none()),
        ),
        (
            "a session its last child left",
            server.sessions.values().any(|row| row.may_be_gone),
        ),
        (
            "a name that can't be shown",
            org.resources()
                .any(|row| readable(row.name.as_deref()) != row.name),
        ),
        (
            "a session name that can't be shown",
            org.sessions().any(|row| session_name(row) != row.name),
        ),
        ("a run zero", runs.clone().any(|run| run.id.get() == 0)),
        (
            "parents that go round",
            org.resources().any(|row| goes_round(org, row)),
        ),
        ("a tab as deep as may be", deepest == limits::DEEPEST),
        ("a tab written too deep, that fits", {
            let taken = |row| limits::is_taken(row);
            deepest <= limits::DEEPEST && !org.arrangements().all(taken)
        }),
        (
            "a session name too long",
            org.sessions().any(|row| row.name.len() > LONGEST),
        ),
        ("an end nobody noted", runs.any(contradicts)),
    ];
    let met = all.into_iter().filter(|(_, met)| *met);
    met.map(|(what, _)| what).collect()
}

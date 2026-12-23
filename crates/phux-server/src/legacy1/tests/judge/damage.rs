//! Records that 1.x opens but today's 1.x would not write: what a crash, an
//! older version, an old client or a careless hand may have left.

use phux_core::{
    ActivationId, Arrangement, EntryRef, EntryTarget, ExecState, ExitOutcome, Group,
    LaunchDiagnostic, LaunchStage, LayoutNode, Org, Outcome, Resource, ResourceKey, ResourceKind,
    Session, SessionLifetime, SplitDir,
};

use super::super::world::Dice;

struct Rows {
    sessions: Vec<Session>,
    resources: Vec<Resource>,
    layouts: Vec<Arrangement>,
}

/// `org` with something wrong in it, or `None` if 1.x would not open that.
pub(super) fn damage(org: &Org, seed: u64) -> Option<Org> {
    let mut dice = Dice(seed);
    let mut rows = Rows {
        sessions: org.sessions().cloned().collect(),
        resources: org.resources().cloned().collect(),
        layouts: org.arrangements().cloned().collect(),
    };
    let kinds: [fn(&mut Rows, &mut Dice) -> Option<()>; 9] = [
        runs, names, parents, stray, places, tabs, dividers, lifetimes, deep,
    ];
    for _ in 0..3 {
        // One that finds nothing to spoil spoils nothing.
        dice.of(&kinds)?(&mut rows, &mut dice);
    }
    Org::restore(
        *org.authority(),
        org.instance(),
        rows.sessions,
        rows.resources,
        rows.layouts,
        org.receipts().cloned(),
    )
    .ok()
}

fn runs(rows: &mut Rows, dice: &mut Dice) -> Option<()> {
    let states = [
        ExecState::Starting,
        ExecState::Running,
        ExecState::Stopping,
        ExecState::Completed,
        ExecState::Completed,
        ExecState::Failed,
        ExecState::Failed,
        ExecState::Lost,
        ExecState::Abandoned,
    ];
    let both = ExitOutcome {
        status: Some(3),
        signal: Some(9),
    };
    let outcomes = [
        None,
        Some(Outcome::Unobserved),
        Some(Outcome::Exit(both)),
        Some(Outcome::Exit(ExitOutcome::UNKNOWN)),
        Some(Outcome::Exit(ExitOutcome::exited(4))),
    ];
    let reached = [
        LaunchStage::Pty,
        LaunchStage::Spawn,
        LaunchStage::Cwd,
        LaunchStage::Exec,
        LaunchStage::Handshake,
        LaunchStage::Engine,
    ];
    for row in &mut rows.resources {
        let Some(run) = row.activation.as_mut().filter(|_| dice.one_in(2)) else {
            continue;
        };
        run.state = dice.of(&states)?;
        run.outcome = dice.of(&outcomes)?;
        if dice.one_in(6) {
            run.id = ActivationId::ZERO;
        }
        run.ended = dice.one_in(2).then_some(run.started);
        run.diagnostic = dice.one_in(2).then_some(LaunchDiagnostic {
            stage: dice.of(&reached)?,
            errno: dice.one_in(2).then_some(2),
        });
        // Written only together with the start, whatever the version.
        if run.state == ExecState::Starting {
            run.host_proc = None;
        }
    }
    Some(())
}

/// Names that hold what can't be shown, or nothing else.
fn names(rows: &mut Rows, dice: &mut Dice) -> Option<()> {
    let names = ["", " \t", "\u{7}", "a\tb", "\u{1b}[1mbold", " kept "].map(str::to_owned);
    for row in &mut rows.resources {
        if dice.one_in(2) {
            row.name = Some(dice.of(&names)?);
        }
    }
    let groups = rows
        .layouts
        .iter_mut()
        .flat_map(|layout| &mut layout.groups);
    for group in groups {
        if dice.one_in(2) {
            group.name = Some(dice.of(&names)?);
        }
    }
    // Longer than any may be, in letters that are not cut in half.
    let mut some = names.to_vec();
    some.push("ä".repeat(200));
    for row in &mut rows.sessions {
        if dice.one_in(6) {
            row.name = dice.of(&some)?;
        }
    }
    Some(())
}

/// A parent that is gone, is no terminal, is somewhere else, or is the pane
/// itself. Two may name each other.
fn parents(rows: &mut Rows, dice: &mut Dice) -> Option<()> {
    let mut all: Vec<_> = rows.resources.iter().map(|row| row.key).collect();
    all.push(ResourceKey::from_bytes([0xee; 16]));
    for row in &mut rows.resources {
        let parent = dice.of(&all)?;
        if dice.one_in(3) {
            row.provenance.parent = Some(parent);
        }
    }
    if let [first, second, ..] = &mut rows.resources[..]
        && dice.one_in(3)
    {
        first.provenance.parent = Some(second.key);
        second.provenance.parent = Some(first.key);
    }
    Some(())
}

/// A pane, a child often, listed in another session than it was.
fn stray(rows: &mut Rows, dice: &mut Dice) -> Option<()> {
    let children = |row: &&mut Resource| row.kind.requires_parent();
    let mut some: Vec<_> = rows.resources.iter_mut().filter(children).collect();
    let at = dice.of(&(0..some.len()).collect::<Vec<_>>())?;
    let row = &mut *some[at];
    let to = dice.of(&rows.sessions.iter().map(|s| s.key).collect::<Vec<_>>())?;
    let from = std::mem::replace(&mut row.session, to);
    if from == to {
        return None;
    }
    let key = row.key;
    for session in &mut rows.sessions {
        session.members.retain(|member| *member != key);
        session.recent = session.recent.filter(|recent| *recent != key);
        if session.key == to {
            session.members.push(key);
        }
    }
    for layout in &mut rows.layouts {
        layout.prune(key);
    }
    let layout = layout_of(rows, to)?;
    if dice.one_in(2) {
        layout.groups.push(alone(dice, key)?);
    }
    Some(())
}

fn layout_of(rows: &mut Rows, session: phux_core::SessionKey) -> Option<&mut Arrangement> {
    let row = rows.sessions.iter().find(|row| row.key == session)?;
    let key = row.arrangement?;
    rows.layouts.iter_mut().find(|layout| layout.key == key)
}

fn bytes(dice: &mut Dice) -> Option<[u8; 16]> {
    let mut id = [0; 16];
    for byte in &mut id {
        *byte = dice.of(&(0..=255).collect::<Vec<u8>>())?;
    }
    Some(id)
}

fn alone(dice: &mut Dice, key: ResourceKey) -> Option<Group> {
    Some(Group {
        id: bytes(dice)?,
        name: None,
        tree: LayoutNode::Leaf(EntryRef::member(bytes(dice)?, key)),
        locked: dice.one_in(2),
    })
}

/// A tab of panes that are somewhere already, and of jobs.
fn places(rows: &mut Rows, dice: &mut Dice) -> Option<()> {
    let session = dice.of(&rows.sessions)?;
    let members: Vec<_> = session.members.clone();
    let kind = |key: &ResourceKey| {
        let row = rows.resources.iter().find(|row| row.key == *key);
        row.map(|row| row.kind)
    };
    let jobs = |key: &&ResourceKey| kind(key) == Some(ResourceKind::Process);
    let jobs: Vec<_> = members.iter().filter(jobs).copied().collect();
    let mut strip = Vec::new();
    for _ in 0..4 {
        let from = if dice.one_in(3) { &jobs } else { &members };
        let elsewhere = || EntryTarget::Satellite {
            host: "attic".to_owned(),
            id: 7,
        };
        let target = dice.of(from).map_or_else(elsewhere, EntryTarget::Member);
        strip.push(EntryRef::new(bytes(dice)?, target));
    }
    let shown = dice.of(&[0, 1])?;
    let first = EntryRef::from_strip(strip.split_off(2), shown)?;
    let second = EntryRef::from_strip(strip, shown)?;
    let group = Group {
        id: bytes(dice)?,
        name: Some("spoiled".to_owned()),
        tree: LayoutNode::Split {
            dir: SplitDir::Vertical,
            ratio: 0.25,
            left: Box::new(LayoutNode::Leaf(first)),
            right: Box::new(LayoutNode::Leaf(second)),
        },
        locked: dice.one_in(2),
    };
    let to_front = dice.one_in(2);
    let layout = layout_of(rows, session.key)?;
    let at = if to_front { 0 } else { layout.groups.len() };
    layout.groups.insert(at, group);
    Some(())
}

/// The same tab id in two sessions, and locks.
fn tabs(rows: &mut Rows, dice: &mut Dice) -> Option<()> {
    for layout in &mut rows.layouts {
        for (at, group) in (1_u8..).zip(&mut layout.groups) {
            if dice.one_in(2) {
                group.id = [at; 16];
            }
            group.locked ^= dice.of(&[true, false, false])?;
        }
    }
    Some(())
}

/// Dividers dragged to anywhere, most of them between two shares.
fn dividers(rows: &mut Rows, dice: &mut Dice) -> Option<()> {
    let some: Vec<u16> = (1..10_000).collect();
    for layout in &mut rows.layouts {
        for group in &mut layout.groups {
            group.tree.for_each_ratio_mut(&mut |ratio| {
                let part = dice.of(&some).map_or(0.5, f32::from);
                *ratio = (part + 0.7) / 10_001.0;
            });
        }
    }
    dice.of(&[()])
}

/// One tab as deep as may be, or deeper than anyone may ask for today.
fn deep(rows: &mut Rows, dice: &mut Dice) -> Option<()> {
    let groups = rows.layouts.iter_mut();
    let mut groups: Vec<_> = groups.flat_map(|layout| &mut layout.groups).collect();
    let at = dice.of(&(0..groups.len()).collect::<Vec<_>>())?;
    super::limits::deepen(groups[at], dice)
}

fn lifetimes(rows: &mut Rows, dice: &mut Dice) -> Option<()> {
    for row in &mut rows.sessions {
        row.awaiting_organization = dice.one_in(2);
        if dice.one_in(2) {
            row.lifetime = SessionLifetime::Ephemeral;
        }
    }
    // Intake never is.
    let intake = rows.sessions.iter_mut().min_by_key(|row| row.created);
    intake?.lifetime = SessionLifetime::Persistent;
    Some(())
}

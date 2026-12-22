//! That the judge sees: one thing wrong at a time, put into the model by
//! hand, must be named for what it is.

use phux_core::block::{
    self, Axis, BlockKey, LayoutNode as Layout, Model, OnEnd, Outcome, RunState, Share, Stack,
};
use phux_core::{
    Activation, ActivationId, Actor, Arrangement, ArrangementKey, ArrangementOwner, Attrs,
    AuthorityId, EntryRef, EntryTarget, ExecState, ExitOutcome, ExitPolicy, Group, InstanceId,
    LayoutNode, OperationId, Org, Resource, ResourceKey, ResourceKind, Revision, Session,
    SessionKey, SessionLifetime, SplitDir, Stamp,
};

use super::super::super::Kept;
use super::{Kind, judge};

const INTAKE: SessionKey = SessionKey::from_bytes([8; 16]);
const WORK: SessionKey = SessionKey::from_bytes([1; 16]);

const fn key(n: u8) -> ResourceKey {
    ResourceKey::from_bytes([n; 16])
}

fn pane(n: u8, kind: ResourceKind, parent: Option<u8>) -> Resource {
    let ended = kind == ResourceKind::Process;
    let mut run = Activation::starting(ActivationId(3), InstanceId::from_bytes([7; 16]), Stamp(5));
    run.state = if ended {
        ExecState::Completed
    } else {
        ExecState::Running
    };
    run.outcome = ended.then_some(phux_core::Outcome::Exit(ExitOutcome::exited(4)));
    run.ended = ended.then_some(Stamp(6));
    Resource {
        key: key(n),
        session: WORK,
        name: Some(format!("pane {n}")),
        kind,
        provenance: phux_core::Provenance {
            created_by: Actor::owner(),
            operation: OperationId::from_bytes([3; 16]),
            parent: parent.map(key),
        },
        launch: None,
        on_exit: ExitPolicy::Remove,
        durable_result: false,
        activation: Some(run),
        revision: Revision::FIRST,
    }
}

fn session(key: SessionKey, name: &str, members: Vec<ResourceKey>, layout: u8) -> Session {
    Session {
        key,
        name: name.to_owned(),
        lifetime: SessionLifetime::Persistent,
        awaiting_organization: false,
        members,
        arrangement: Some(ArrangementKey::from_bytes([layout; 16])),
        attrs: Attrs::default(),
        created: Stamp(1),
        revision: Revision::FIRST,
        recent: None,
    }
}

fn slot(strip: &[u8], front: usize) -> Result<LayoutNode<EntryRef>, String> {
    let entry = |n: &u8| {
        let target = if *n == 0 {
            EntryTarget::Satellite {
                host: "attic".to_owned(),
                id: 7,
            }
        } else {
            EntryTarget::Member(key(*n))
        };
        EntryRef::new([100 + *n; 16], target)
    };
    let strip = strip.iter().map(entry).collect();
    let slot = EntryRef::from_strip(strip, front).ok_or("an empty strip")?;
    Ok(LayoutNode::Leaf(slot))
}

/// Four panes in a locked tab, a third part to the left, one of them behind
/// another; a second tab; a conversation drawn nowhere and a job.
pub(super) fn sample() -> Result<Org, String> {
    let split = |dir, ratio, left, right| LayoutNode::Split {
        dir,
        ratio,
        left: Box::new(left),
        right: Box::new(right),
    };
    let right = split(SplitDir::Vertical, 0.666_66, slot(&[4], 0)?, slot(&[0], 0)?);
    let tree = split(SplitDir::Horizontal, 0.3, slot(&[1, 2, 3], 1)?, right);
    let group = |id, name: Option<&str>, tree, locked| Group {
        id: [id; 16],
        name: name.map(str::to_owned),
        tree,
        locked,
    };
    let groups = vec![
        group(20, Some("build"), tree, true),
        group(21, None, slot(&[5], 0)?, false),
    ];
    let layout = |layout: u8, owner, groups| Arrangement {
        key: ArrangementKey::from_bytes([layout; 16]),
        owner: ArrangementOwner::Session(owner),
        groups,
        revision: Revision::FIRST,
    };
    let terminals = (1..=5).map(|n| pane(n, ResourceKind::Terminal, None));
    let mut panes: Vec<_> = terminals.collect();
    panes.push(pane(6, ResourceKind::AgentSession, Some(1)));
    panes.push(pane(7, ResourceKind::Process, None));
    let members = panes.iter().map(|pane| pane.key).collect();
    let restored = Org::restore(
        phux_core::org::Authority {
            id: AuthorityId::from_bytes([9; 16]),
            inbox_session: INTAKE,
        },
        InstanceId::from_bytes([7; 16]),
        vec![
            session(INTAKE, "intake", Vec::new(), 30),
            session(WORK, "work", members, 31),
        ],
        panes,
        vec![layout(30, INTAKE, Vec::new()), layout(31, WORK, groups)],
        [],
    );
    restored.map_err(|why| why.to_string())
}

type Rows = block::Rows;

fn block_of(rows: &mut Rows, n: u8) -> Option<&mut block::Block> {
    let key = BlockKey::from_bytes([n; 16]);
    rows.blocks.iter_mut().find(|block| block.key == key)
}

/// The tab of four, and the split it is.
fn split(rows: &mut Rows) -> Option<&mut block::Split<Stack>> {
    let tabs = rows.tabs.iter_mut();
    let mut splits = tabs.filter_map(|tab| match &mut tab.layout {
        Layout::Split(split) => Some(&mut **split),
        Layout::Leaf(_) => None,
    });
    splits.next()
}

fn strip(rows: &mut Rows, order: [u8; 3], front: u16) -> Option<()> {
    let order = order.map(|n| BlockKey::from_bytes([n; 16]));
    let stack = Stack::new(order.to_vec(), front).ok()?;
    split(rows)?.first = Layout::Leaf(stack);
    Some(())
}

type Spoil = fn(&mut Rows) -> Option<()>;

const WRONG: [(&[Kind], Spoil); 23] = [
    (&[Kind::SplitDirection], |rows| {
        split(rows)?.axis = Axis::Column;
        Some(())
    }),
    (&[Kind::SplitDivider], |rows| {
        split(rows)?.share = Share::new(3001).ok()?;
        Some(())
    }),
    (&[Kind::SplitDivider], |rows| {
        let split = split(rows)?;
        split.share = split.share.rest();
        Some(())
    }),
    (&[Kind::SplitShape], |rows| {
        let split = split(rows)?;
        std::mem::swap(&mut split.first, &mut split.second);
        Some(())
    }),
    (&[Kind::StackFront], |rows| strip(rows, [1, 2, 3], 0)),
    (&[Kind::StripOrder], |rows| strip(rows, [2, 1, 3], 0)),
    (&[Kind::TabLock], |rows| {
        rows.tabs.iter_mut().for_each(|tab| tab.locked = false);
        Some(())
    }),
    (&[Kind::TabName], |rows| {
        let mut unnamed = rows.tabs.iter_mut().filter(|tab| tab.name.is_none());
        unnamed.next()?.name = Some("2".to_owned());
        Some(())
    }),
    (&[Kind::TabOrder], |rows| {
        rows.sessions.iter_mut().for_each(|row| row.tabs.reverse());
        Some(())
    }),
    (&[Kind::PaneParent], |rows| {
        block_of(rows, 6)?.bound_to = Some(BlockKey::from_bytes([2; 16]));
        Some(())
    }),
    (&[Kind::PaneParent, Kind::PaneFacts], |rows| {
        let child = block_of(rows, 6)?;
        child.bound_to = None;
        child.facts.known.needs_binding = false;
        Some(())
    }),
    (&[Kind::PaneRunsIn], |rows| {
        block_of(rows, 6)?.runs_in = None;
        Some(())
    }),
    (&[Kind::PaneFacts], |rows| {
        block_of(rows, 5)?.facts.known.can_run_again = false;
        Some(())
    }),
    (&[Kind::PaneName], |rows| {
        block_of(rows, 5)?.name = None;
        Some(())
    }),
    (&[Kind::PaneProgram], |rows| {
        block_of(rows, 5)?.made_by.known.flavor = "command".parse().ok()?;
        Some(())
    }),
    (&[Kind::PaneEndPolicy], |rows| {
        block_of(rows, 5)?.on_end = OnEnd::Keep;
        Some(())
    }),
    (&[Kind::PaneWhyNotShown], |rows| {
        let detached = block_of(rows, 6)?.detached.as_mut()?;
        detached.known.why = block::Why::Hidden.into();
        Some(())
    }),
    (&[Kind::PaneMissing], |rows| {
        rows.blocks
            .retain(|block| block.key != BlockKey::from_bytes([7; 16]));
        Some(())
    }),
    (&[Kind::RunState], |rows| {
        block_of(rows, 5)?.run.as_mut()?.known.state = RunState::Lost;
        Some(())
    }),
    (&[Kind::RunNumber], |rows| {
        block_of(rows, 5)?.run.as_mut()?.known.id = block::RunId(4);
        Some(())
    }),
    (&[Kind::RunOutcome], |rows| {
        let outcome = Outcome::Exited { code: 0 };
        block_of(rows, 7)?.run.as_mut()?.known.outcome = Some(outcome.into());
        Some(())
    }),
    (&[Kind::SessionAwaiting], |rows| {
        rows.sessions.iter_mut().for_each(|row| row.awaiting = true);
        Some(())
    }),
    (&[Kind::GuessedRole], |rows| {
        let party = block::Party::Block(block::BlockRef {
            host: rows.host,
            block: BlockKey::from_bytes([1; 16]),
        });
        let who = block::Attribution {
            party: party.into(),
            evidence: block::Evidence::Issued.into(),
            label: None,
        };
        block_of(rows, 5)?.acts_for = block::ActsFor::One(Box::new(who.into())).into();
        Some(())
    }),
];

#[test]
fn each_wrong_thing_is_named_for_what_it_is() -> Result<(), String> {
    let org = sample()?;
    let load = |rows| Model::load(rows).map_err(|broken| format!("{broken:?}"));
    let kept = Kept::start(&org);
    let right = kept.model().map_err(|lost| format!("{lost:?}"))?;
    assert_eq!(judge(&org, right).to_string(), "no difference");
    for (at, (kinds, spoil)) in WRONG.iter().enumerate() {
        let mut rows = right.clone().into_rows();
        spoil(&mut rows).ok_or_else(|| format!("nothing to spoil for {at}: {kinds:?}"))?;
        let report = judge(&org, &load(rows)?);
        let alone = report.0.keys().eq(*kinds);
        // A tree turned round has other panes on each side as well.
        assert!(alone, "{at}: {kinds:?} was reported as {report}");
    }
    Ok(())
}

/// A job in front of a stack is never drawn. The next one in the strip comes
/// to the front, or the last if it was the last itself.
#[test]
fn when_the_front_is_not_drawn_the_next_one_is() -> Result<(), String> {
    let sample = sample()?;
    for (strip, front) in [([1, 7, 3], 1), ([7, 1, 3], 0), ([1, 3, 7], 2)] {
        let mut layouts: Vec<_> = sample.arrangements().cloned().collect();
        let mut groups = layouts.iter_mut().flat_map(|layout| &mut layout.groups);
        groups.next().ok_or("no tab")?.tree = slot(&strip, front)?;
        let authority = sample.authority();
        let org = Org::restore(
            *authority,
            sample.instance(),
            sample.sessions().cloned(),
            sample.resources().cloned(),
            layouts,
            [],
        );
        let org = org.map_err(|why| why.to_string())?;
        let kept = Kept::start(&org);
        let model = kept.model().map_err(|lost| format!("{lost:?}"))?;
        assert_eq!(judge(&org, model).to_string(), "no difference", "{strip:?}");
    }
    Ok(())
}

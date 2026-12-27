//! How the 1.x records that have no exact place in the model are read.

use phux_core::block::{Axis, LayoutNode, Model, Outcome, Record, RunState, Share, Tab};
use phux_core::{
    Activation, ActivationId, Actor, Arrangement, ArrangementKey, ArrangementOwner, Attrs,
    Authority, AuthorityId, EntryRef, EntryTarget, ExecState, ExitOutcome, ExitPolicy, Group,
    InstanceId, OperationId, Org, Provenance, Resource, ResourceKey, ResourceKind, Revision,
    Session, SessionKey, SessionLifetime, SplitDir, Stamp,
};

use super::super::take::{block_key, tab_key, take};

const INTAKE: SessionKey = SessionKey::from_bytes([1; 16]);
const WORK: SessionKey = SessionKey::from_bytes([2; 16]);

const fn key(n: u8) -> ResourceKey {
    ResourceKey::from_bytes([n; 16])
}

fn resource(n: u8, session: SessionKey, kind: ResourceKind, parent: Option<u8>) -> Resource {
    Resource {
        key: key(n),
        session,
        name: None,
        kind,
        provenance: Provenance {
            created_by: Actor::owner(),
            operation: OperationId::from_bytes([0; 16]),
            parent: parent.map(key),
        },
        launch: None,
        on_exit: ExitPolicy::Retain,
        durable_result: false,
        activation: None,
        revision: Revision::FIRST,
    }
}

fn terminal(n: u8, session: SessionKey) -> Resource {
    resource(n, session, ResourceKind::Terminal, None)
}

fn entry(id: u8, shows: u8) -> EntryRef {
    EntryRef::member([id; 16], key(shows))
}

fn group(id: u8, tree: phux_core::LayoutNode<EntryRef>) -> Group {
    Group {
        id: [id; 16],
        name: None,
        tree,
        locked: false,
    }
}

fn leaf(id: u8, shows: u8) -> phux_core::LayoutNode<EntryRef> {
    phux_core::LayoutNode::Leaf(entry(id, shows))
}

/// Two sessions, the intake made last, with these blocks and groups.
fn org(resources: Vec<Resource>, intake: Vec<Group>, work: Vec<Group>) -> Result<Org, String> {
    let session = |key: SessionKey, created| Session {
        key,
        name: format!("{key}"),
        lifetime: SessionLifetime::Persistent,
        awaiting_organization: false,
        members: resources
            .iter()
            .filter(|row| row.session == key)
            .map(|row| row.key)
            .collect(),
        arrangement: Some(ArrangementKey::from_bytes(*key.as_bytes())),
        attrs: Attrs::default(),
        created: Stamp(created),
        revision: Revision::FIRST,
        recent: None,
    };
    let arrangement = |key: SessionKey, groups| Arrangement {
        key: ArrangementKey::from_bytes(*key.as_bytes()),
        owner: ArrangementOwner::Session(key),
        groups,
        revision: Revision::FIRST,
    };
    Org::restore(
        Authority {
            id: AuthorityId::from_bytes([3; 16]),
            inbox_session: INTAKE,
        },
        InstanceId::from_bytes([4; 16]),
        [session(WORK, 1), session(INTAKE, 2)],
        resources,
        [arrangement(INTAKE, intake), arrangement(WORK, work)],
        [],
    )
    .map_err(|broken| broken.to_string())
}

fn read(org: &Org) -> Result<Model, String> {
    Model::load(take(org)).map_err(|broken| format!("{broken:?}"))
}

fn tabs(model: &Model, session: SessionKey) -> Vec<&Tab> {
    let row = model.session(session);
    let keys = row.map_or(&[][..], |row| &row.tabs).iter();
    keys.filter_map(|key| model.tab(*key)).collect()
}

#[test]
fn a_pane_in_two_spots_is_in_the_first_and_an_empty_tab_goes() -> Result<(), String> {
    let split = phux_core::LayoutNode::Split {
        dir: SplitDir::Vertical,
        ratio: 0.000_001,
        left: Box::new(leaf(20, 10)),
        right: Box::new(leaf(21, 11)),
    };
    let mut again = group(6, leaf(22, 11));
    again.locked = true;
    let groups = vec![group(7, leaf(23, 11)), group(5, split), again];
    let org = org(
        vec![terminal(10, WORK), terminal(11, WORK)],
        Vec::new(),
        groups,
    )?;
    let model = read(&org)?;
    let shown: Vec<Vec<_>> = tabs(&model, WORK)
        .iter()
        .map(|tab| tab.blocks().collect())
        .collect();
    assert_eq!(shown, [vec![block_key(key(11))], vec![block_key(key(10))]]);
    Ok(())
}

#[test]
fn a_stack_keeps_its_order_and_shows_the_next_when_its_front_goes() -> Result<(), String> {
    // Shown elsewhere first: 11, which one slot has in front.
    let cases: [(&[u8], usize, &[u8], u8); 4] = [
        (&[12, 10, 13], 1, &[12, 10, 13], 10),
        (&[12, 11, 13], 1, &[12, 13], 13),
        (&[12, 13, 11], 2, &[12, 13], 13),
        (&[11, 12, 13], 2, &[12, 13], 13),
    ];
    for (strip, shown, left, front) in cases {
        let strip = strip.iter().zip(30..).map(|(n, id)| entry(id, *n));
        let slot = EntryRef::from_strip(strip.collect(), shown).ok_or("empty")?;
        let slot = phux_core::LayoutNode::Leaf(slot);
        let groups = vec![group(5, leaf(20, 11)), group(6, slot)];
        let blocks = (10..14).map(|n| terminal(n, WORK)).collect();
        let model = read(&org(blocks, Vec::new(), groups)?)?;
        let LayoutNode::Leaf(stack) = &tabs(&model, WORK)[1].layout else {
            return Err("not one spot".to_owned());
        };
        let left: Vec<_> = left.iter().map(|n| block_key(key(*n))).collect();
        assert_eq!(stack.blocks(), left);
        assert_eq!(stack.default_front(), block_key(key(front)));
    }
    Ok(())
}

#[test]
fn a_divider_is_the_nearest_share_there_is() -> Result<(), String> {
    for (ratio, share) in [
        (0.333_333_34, 3333),
        // Just under, as an f32.
        (0.29, 2900),
        (0.000_001, 1),
        (0.999_999_9, 9999),
    ] {
        let split = phux_core::LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio,
            left: Box::new(leaf(20, 10)),
            right: Box::new(leaf(21, 11)),
        };
        let blocks = vec![terminal(10, WORK), terminal(11, WORK)];
        let model = read(&org(blocks, Vec::new(), vec![group(5, split)])?)?;
        let layout = &tabs(&model, WORK)[0].layout;
        let LayoutNode::Split(split) = layout else {
            return Err("not split".to_owned());
        };
        assert_eq!(
            (split.axis, Ok(split.share)),
            (Axis::Row, Share::new(share))
        );
    }
    Ok(())
}

#[test]
fn a_tab_has_the_same_key_whatever_else_there_is() -> Result<(), String> {
    let blocks = || vec![terminal(10, WORK), terminal(11, INTAKE)];
    let intake = || vec![group(5, leaf(20, 11))];
    let both = read(&org(blocks(), intake(), vec![group(5, leaf(21, 10))])?)?;
    let one = read(&org(blocks(), intake(), Vec::new())?)?;
    let key = tabs(&both, INTAKE)[0].key;
    assert_ne!(key, tabs(&both, WORK)[0].key, "one id in two sessions");
    assert_eq!(key, tabs(&one, INTAKE)[0].key);
    Ok(())
}

#[test]
fn a_session_with_an_odd_name_gets_one_of_its_own() -> Result<(), String> {
    let long = "é".repeat(200);
    for (old, new) in [
        ("ab\t", format!("ab {WORK}")),
        (" ", format!("unnamed {WORK}")),
        (long.as_str(), format!("{} {WORK}", "é".repeat(114))),
        (" fine ", " fine ".to_owned()),
    ] {
        let sound = org(Vec::new(), Vec::new(), Vec::new())?;
        let sessions = sound.sessions().cloned().map(|mut row| {
            row.name = if row.key == WORK { old } else { "ab" }.to_owned();
            row
        });
        let odd = Org::restore(
            *sound.authority(),
            sound.instance(),
            sessions,
            [],
            sound.arrangements().cloned(),
            [],
        )
        .map_err(|broken| broken.to_string())?;
        let model = read(&odd)?;
        assert_eq!(
            model.session(WORK).map(|row| row.name.as_str()),
            Some(new.as_str())
        );
        assert_eq!(
            model.session(INTAKE).map(|row| row.name.as_str()),
            Some("ab")
        );
    }
    Ok(())
}

#[test]
fn a_name_is_what_can_be_read_of_it() -> Result<(), String> {
    let long = "é".repeat(200);
    let cases = [
        ("a\tb\u{7}", Some("ab")),
        (" \n", None),
        ("", None),
        (" 1", Some(" 1")),
        (long.as_str(), Some(&long[..256])),
    ];
    for (old, new) in cases {
        let mut tab = group(5, leaf(20, 10));
        tab.name = Some(old.to_owned());
        let mut block = terminal(10, WORK);
        block.name = Some(old.to_owned());
        let model = read(&org(vec![block], Vec::new(), vec![tab])?)?;
        assert_eq!(tabs(&model, WORK)[0].name.as_deref(), new);
        let block = model.block(block_key(key(10)));
        assert_eq!(block.and_then(|block| block.name.as_deref()), new);
    }
    Ok(())
}

#[test]
fn a_child_is_where_its_parent_is_and_free_without_one() -> Result<(), String> {
    let blocks = vec![
        terminal(10, WORK),
        resource(11, INTAKE, ResourceKind::AgentSession, Some(10)),
        resource(12, INTAKE, ResourceKind::Document, Some(99)),
        // Opened from the first, and not bound to it.
        resource(13, INTAKE, ResourceKind::Terminal, Some(10)),
    ];
    let intake = vec![group(5, leaf(20, 11)), group(6, leaf(21, 12))];
    let model = read(&org(blocks, intake, Vec::new())?)?;
    let block = |n| model.block(block_key(key(n))).ok_or("missing");
    let child = block(11)?;
    assert_eq!(
        (child.session, child.bound_to),
        (WORK, Some(block_key(key(10))))
    );
    assert!(child.detached.is_some());
    let free = block(12)?;
    assert_eq!((free.session, free.bound_to), (INTAKE, None));
    assert!(!free.facts.needs_binding && free.detached.is_none());
    assert_eq!((block(13)?.session, block(13)?.bound_to), (INTAKE, None));
    assert_eq!(tabs(&model, INTAKE).len(), 1);
    Ok(())
}

#[test]
fn run_zero_is_the_first() -> Result<(), String> {
    let mut block = terminal(10, WORK);
    let instance = InstanceId::from_bytes([4; 16]);
    block.activation = Some(Activation::starting(ActivationId(0), instance, Stamp(9)));
    let model = read(&org(vec![block], Vec::new(), Vec::new())?)?;
    let run = model
        .block(block_key(key(10)))
        .and_then(|row| row.run.as_ref());
    assert_eq!(run.map(|run| run.id.get()), Some(1));
    Ok(())
}

#[test]
fn a_run_says_what_the_state_says() -> Result<(), String> {
    let exit = |outcome| Some(phux_core::Outcome::Exit(outcome));
    let failed = |stage: &str| Outcome::NotStarted {
        stage: stage.to_owned(),
        errno: None,
    };
    let unobserved = Some(phux_core::Outcome::Unobserved);
    let zero = exit(ExitOutcome::exited(0));
    let cases = [
        (ExecState::Running, zero, RunState::Running, None),
        (ExecState::Lost, zero, RunState::Lost, None),
        (
            ExecState::Completed,
            zero,
            RunState::Ended,
            Some(Outcome::Exited { code: 0 }),
        ),
        (
            ExecState::Completed,
            exit(ExitOutcome::UNKNOWN),
            RunState::Ended,
            Some(Outcome::Finished { ok: false }),
        ),
        (
            ExecState::Completed,
            None,
            RunState::Ended,
            Some(Outcome::Unobserved),
        ),
        (
            ExecState::Abandoned,
            zero,
            RunState::Ended,
            Some(Outcome::Unobserved),
        ),
        (
            ExecState::Failed,
            zero,
            RunState::Failed,
            Some(failed("unknown")),
        ),
        (
            ExecState::Failed,
            unobserved,
            RunState::Failed,
            Some(failed("interrupted")),
        ),
    ];
    for (state, outcome, is, how) in cases {
        let mut block = terminal(10, WORK);
        let start =
            Activation::starting(ActivationId(4), InstanceId::from_bytes([4; 16]), Stamp(9));
        block.activation = Some(Activation {
            state,
            outcome,
            ..start
        });
        let model = read(&org(vec![block], Vec::new(), Vec::new())?)?;
        let block = model.block(block_key(key(10)));
        let run = block.and_then(|block| block.run.as_ref()).ok_or("no run")?;
        assert_eq!((run.id.get(), run.state), (4, is));
        let said = run.outcome.as_ref().and_then(|outcome| outcome.known());
        assert_eq!(said, how.as_ref());
        assert_eq!(run.ended, how.map(|_| Stamp(9)));
    }
    Ok(())
}

#[test]
fn what_no_model_can_hold_is_named() -> Result<(), String> {
    // Deeper than any 1.x server lets through.
    let mut tree = leaf(100, 10);
    for id in 101..=165 {
        tree = phux_core::LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio: 0.5,
            left: Box::new(tree),
            right: Box::new(phux_core::LayoutNode::Leaf(EntryRef::new(
                [id; 16],
                EntryTarget::Satellite {
                    host: "attic".to_owned(),
                    id: 1,
                },
            ))),
        };
    }
    let org = org(vec![terminal(10, WORK)], Vec::new(), vec![group(5, tree)])?;
    let broken = Model::load(take(&org)).err().ok_or("it loaded")?;
    let tab = Record::Tab(tab_key(WORK, [5; 16]));
    assert!(broken.iter().all(|broken| broken.record == tab));
    Ok(())
}

/// Clients list agents by this. A terminal an agent runs in is not one: its
/// conversation is.
#[test]
fn only_an_agents_conversation_converses() -> Result<(), String> {
    let mut blocks = vec![terminal(10, WORK)];
    let kinds = [
        ResourceKind::AgentSession,
        ResourceKind::AccessibilityTree,
        ResourceKind::PixelSurface,
        ResourceKind::Document,
    ];
    let children = kinds.into_iter().zip(11..);
    blocks.extend(children.map(|(kind, n)| resource(n, WORK, kind, Some(10))));
    blocks.push(resource(15, WORK, ResourceKind::Process, None));
    let model = read(&org(blocks, Vec::new(), Vec::new())?)?;
    let converse = model.blocks().filter(|block| block.facts.converses);
    let converse: Vec<_> = converse.map(|block| block.key).collect();
    assert_eq!(converse, [block_key(key(11))]);
    Ok(())
}

#[test]
fn records_that_contradict_each_other_are_refused() -> Result<(), String> {
    type Spoils = fn(&mut Session);
    let cases: [(Spoils, &str); 5] = [
        (
            |row| row.members.clear(),
            "missing from its session's members",
        ),
        (|row| row.members.push(key(11)), "does not point back"),
        (|row| row.members.extend(row.members.clone()), "twice"),
        (|row| row.name = "same".to_owned(), "not unique"),
        (
            |row| row.lifetime = SessionLifetime::Ephemeral,
            "intake session is ephemeral",
        ),
    ];
    let org = org(vec![terminal(10, WORK)], Vec::new(), Vec::new())?;
    let restored = |spoils: Spoils| {
        let mut sessions: Vec<_> = org.sessions().cloned().collect();
        sessions.iter_mut().for_each(spoils);
        let resources = org.resources().cloned();
        let arrangements = org.arrangements().cloned();
        let (authority, instance) = (*org.authority(), org.instance());
        Org::restore(authority, instance, sessions, resources, arrangements, [])
            .map_err(|broken| broken.to_string())
    };
    assert_eq!(restored(|_| {})?, org);
    for (spoils, says) in cases {
        let refused = restored(spoils).err().unwrap_or_default();
        assert!(refused.ends_with(says), "{says}: {refused:?}");
    }
    Ok(())
}

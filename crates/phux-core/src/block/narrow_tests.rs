//! The narrow check against the full one, on models no request would make.
//!
//! Requests hardly ever break a rule, so they say little about whether the
//! narrow check would notice. Here rows are changed, added and removed at
//! random, through the same writes that keep the indexes.

use std::collections::BTreeSet;
use std::sync::Arc;

use proptest::prelude::*;

use super::super::ids::Alias;
use super::super::layout::{LayoutNode, Stack};
use super::super::map::Map;
use super::super::model::External;
use super::super::open::Open;
use super::super::ops::Caller;
use super::super::party::{ActsFor, Party, Reach};
use super::super::record::{Detached, OnEnd, Why};
use super::super::run::{Owed, PendingClose, PendingStop, Run, RunState};
use super::super::session::Session;
use super::super::{
    BlockRef, CreatorGeneration, CreatorName, EndsWith, ExternalId, Extra, Facts, FlavorRef, Kept,
};
use super::*;
use crate::activation::{SessionLifetime, Stamp};
use crate::keys::{InstanceId, Revision};
use crate::session::Attrs;

const HOST: HostKey = HostKey::from_bytes([0xaa; 16]);
const FAR: HostKey = HostKey::from_bytes([0xbb; 16]);

/// Bound to each other, the last [`MAX_BOUND_DEPTH`] less one deep.
const CHAIN: std::ops::RangeInclusive<u8> = 100..=162;

const fn session(n: u8) -> SessionKey {
    SessionKey::from_bytes([n; 16])
}

const fn tab(n: u8) -> TabKey {
    TabKey::from_bytes([n; 16])
}

const fn block(n: u8) -> BlockKey {
    BlockKey::from_bytes([n; 16])
}

fn layout(blocks: &[u8]) -> Option<LayoutNode<Stack>> {
    let blocks = blocks.iter().map(|n| block(*n)).collect();
    Stack::new(blocks, 0).ok().map(LayoutNode::Leaf)
}

fn name(id: u8) -> Option<(CreatorName, ExternalId)> {
    Some(("a.b".parse().ok()?, format!("id {id}").parse().ok()?))
}

fn a_run(id: u64) -> Run {
    Run {
        id: RunId(id),
        server: InstanceId::from_bytes([1; 16]),
        generation: CreatorGeneration::FIRST,
        state: RunState::Running,
        started: Stamp(1),
        ended: None,
        outcome: None,
        proc: None,
        stop: None,
        why: None,
    }
}

fn claim(id: u8, of: u8) -> Option<External> {
    let (creator, id) = name(id)?;
    Some(External {
        creator,
        id,
        block: block(of),
        closed: None,
        last_run: None,
        last_revision: None,
        left: None,
        unshared: false,
        given: false,
        reach: None,
        extra: Extra::new(),
    })
}

fn close(n: u8, target: CloseTarget) -> PendingClose {
    PendingClose {
        close: OperationId::from_bytes([n; 16]),
        by: Caller::server().attribution().into(),
        target,
        asked: Stamp(1),
        until: Stamp(2),
        force: false,
        extra: Extra::new(),
    }
}

fn stop(n: u8, run: Run) -> Option<PendingStop> {
    Some(PendingStop {
        block: block(n),
        creator: name(0)?.0,
        run: run.into(),
        ends_with: EndsWith::Server,
        bound_to: None,
        close: OperationId::from_bytes([1; 16]),
        since: Stamp(1),
        force: false,
        extra: Extra::new(),
    })
}

fn owed(n: u8, host: HostKey) -> Owed {
    Owed {
        host,
        block: block(n),
        close: OperationId::from_bytes([1; 16]),
        since: Stamp(1),
        force: false,
        extra: Extra::new(),
    }
}

/// Sessions 0 (intake) and 1; tab 1 with blocks 1 and 2, tab 2 with block 3;
/// block 4 bound to 1 and drawn in it, block 5 of another host and loose, and
/// block 6 drawn in 2. Session 2 lasts only for block 7. Blocks 100 to 162 are
/// each bound to the one before, one short of the limit. Id 0 names block 1,
/// and there is a close, a stop and an owed close.
fn sound() -> Option<Model> {
    let mut rows = Model::new(HOST, session(0), Stamp(1)).into_rows();
    rows.next_alias = Alias(100);
    rows.sessions.push(Session {
        key: session(1),
        name: "one".to_owned(),
        lifetime: SessionLifetime::Persistent,
        awaiting: false,
        place: None,
        notices: Open::default(),
        tabs: vec![tab(1), tab(2)],
        view: 0,
        attrs: Attrs::default().into(),
        created: Stamp(1),
        needs: BTreeSet::new(),
        revision: Revision::FIRST,
        extra: Extra::new(),
    });
    let mut short = rows.sessions[1].clone();
    short.key = session(2);
    short.name = "two".to_owned();
    short.lifetime = SessionLifetime::Ephemeral;
    short.tabs.clear();
    rows.sessions.push(short);
    for (n, blocks) in [(1, &[1, 2][..]), (2, &[3])] {
        rows.tabs.push(Tab {
            key: tab(n),
            session: session(1),
            name: None,
            locked: false,
            layout: layout(blocks)?,
            needs: BTreeSet::new(),
            revision: Revision::FIRST,
            extra: Extra::new(),
        });
    }
    let facts = Facts {
        can_be_bound_to: true,
        ..Facts::UNSEEN
    };
    for n in (1..=7_u8).chain(CHAIN) {
        let why = match n {
            4 => Why::ShownWith { block: block(1) },
            6 => Why::ShownWith { block: block(2) },
            _ => Why::Hidden,
        };
        let (why, since) = (why.into(), Stamp(1));
        let (creator, _) = name(0)?;
        rows.blocks.push(Block {
            key: block(n),
            alias: Alias(u32::from(n)),
            session: session(if n == 7 { 2 } else { 1 }),
            home: if n == 5 { Home::On(FAR) } else { Home::Here },
            borrowed: false,
            facts: facts.into(),
            made_by: FlavorRef {
                creator,
                flavor: "plain".parse().ok()?,
                from: None,
                base: None,
            }
            .into(),
            name: None,
            tags: BTreeSet::new(),
            notices: Open::default(),
            detached: (n > 3).then(|| Detached { why, since }.into()),
            bound_to: match n {
                4 => Some(block(1)),
                101..=162 => Some(block(n - 1)),
                _ => None,
            },
            runs_in: None,
            started_by: Caller::server().attribution().into(),
            chosen: Kept::default(),
            acts_for: ActsFor::Unknown.into(),
            reach: Reach::Granted,
            created: Stamp(1),
            on_end: OnEnd::Remove,
            run: Some(a_run(1).into()),
            external: name(0).filter(|_| n == 1).map(|(_, id)| id),
            needs: BTreeSet::new(),
            revision: Revision::FIRST,
            extra: Extra::new(),
        });
    }
    rows.next_alias = Alias(1000);
    rows.externals.push(claim(0, 1)?);
    rows.closes.push(close(9, CloseTarget::Block(block(2))));
    rows.stops.push(stop(8, a_run(1))?);
    rows.owed.push(owed(9, FAR));
    Model::load(rows).ok()
}

/// One field of a block changed.
#[derive(Debug, Clone, Copy)]
enum HarmBlock {
    Home(bool),
    Session(u8),
    Bind(Option<u8>),
    Show(Option<u8>),
    ActFor(u8),
    Facts(bool, bool, bool),
    Number(u8),
}

fn harm_to_block() -> impl Strategy<Value = HarmBlock> {
    let some = || prop::option::of(1..9_u8);
    let yes = any::<bool>;
    prop_oneof![
        yes().prop_map(HarmBlock::Home),
        (0..3_u8).prop_map(HarmBlock::Session),
        prop::option::of(prop_oneof![1..9_u8, Just(162)]).prop_map(HarmBlock::Bind),
        some().prop_map(HarmBlock::Show),
        (1..9_u8).prop_map(HarmBlock::ActFor),
        (yes(), yes(), yes()).prop_map(|(x, y, z)| HarmBlock::Facts(x, y, z)),
        (1..9_u8).prop_map(HarmBlock::Number),
    ]
}

fn harm_block(b: &mut Block, harm: HarmBlock) {
    match harm {
        HarmBlock::Home(far) => b.home = if far { Home::On(FAR) } else { Home::Here },
        HarmBlock::Session(to) => b.session = session(to),
        HarmBlock::Bind(to) => b.bound_to = to.map(block),
        HarmBlock::Show(with) => {
            let shown = |with| Detached {
                why: Why::ShownWith { block: block(with) }.into(),
                since: Stamp(1),
            };
            b.detached = with.map(|with| shown(with).into());
        }
        HarmBlock::ActFor(to) => {
            let mut who = Caller::server().attribution();
            let to = BlockRef {
                host: HOST,
                block: block(to),
            };
            who.party = Party::Block(to).into();
            b.acts_for = ActsFor::One(Box::new(who.into())).into();
        }
        HarmBlock::Facts(placeable, needs_binding, can_be_bound_to) => {
            let known = b.facts.known;
            b.facts.known = Facts {
                placeable,
                needs_binding,
                can_be_bound_to,
                ..known
            };
        }
        HarmBlock::Number(alias) => b.alias = Alias(u32::from(alias)),
    }
}

/// One thing done to a row, right or wrong. Keys run past the ones there are.
#[derive(Debug, Clone)]
enum Harm {
    DropSession(u8),
    DropTab(u8),
    DropBlock(u8),
    Block(u8, HarmBlock),
    Claim(u8, u8, Option<u8>),
    Fill(u8, Vec<u8>),
    MoveTab(u8, u8),
    Order(u8, Vec<u8>),
    Named(u8, bool),
    Ephemeral(u8),
    Close(u8, CloseTarget),
    Stop(u8, u64, bool),
    Owe(u8, bool),
}

fn harm() -> impl Strategy<Value = Harm> {
    let (s, t, b) = (0..3_u8, 1..4_u8, 1..10_u8);
    let some = prop::option::of(1..9_u8);
    let yes = any::<bool>();
    let target = prop_oneof![
        (0..3_u8).prop_map(|n| CloseTarget::Session(session(n))),
        (1..4_u8).prop_map(|n| CloseTarget::Tab(tab(n))),
        (1..9_u8).prop_map(|n| CloseTarget::Block(block(n))),
    ];
    prop_oneof![
        1 => s.clone().prop_map(Harm::DropSession),
        1 => t.clone().prop_map(Harm::DropTab),
        1 => b.clone().prop_map(Harm::DropBlock),
        4 => (b.clone(), harm_to_block()).prop_map(|(b, harm)| Harm::Block(b, harm)),
        1 => (b.clone(), 0..2_u8, some).prop_map(|(b, id, of)| Harm::Claim(b, id, of)),
        1 => (t.clone(), prop::collection::vec(1..9_u8, 1..4)).prop_map(|(t, b)| Harm::Fill(t, b)),
        1 => (t.clone(), s.clone()).prop_map(|(t, s)| Harm::MoveTab(t, s)),
        1 => (s.clone(), prop::collection::vec(1..4_u8, 0..4)).prop_map(|(s, t)| Harm::Order(s, t)),
        1 => (s.clone(), yes).prop_map(|(s, taken)| Harm::Named(s, taken)),
        1 => s.prop_map(Harm::Ephemeral),
        1 => (t, target).prop_map(|(n, target)| Harm::Close(n, target)),
        1 => (b.clone(), 1..3_u64, yes).prop_map(|(b, run, over)| Harm::Stop(b, run, over)),
        1 => (b, yes).prop_map(|(b, far)| Harm::Owe(b, far)),
    ]
}

fn edit<K: Ord + Clone, V: Clone>(
    rows: &Map<K, Arc<V>>,
    key: &K,
    edit: impl FnOnce(&mut V),
) -> Option<Arc<V>> {
    let mut row = rows.get(key).cloned()?;
    edit(Arc::make_mut(&mut row));
    Some(row)
}

fn change_block(model: &mut Model, touched: &mut Touched, n: u8, edit: impl FnOnce(&mut Block)) {
    touched.blocks.insert(block(n));
    if let Some(row) = self::edit(&model.blocks, &block(n), edit) {
        model.put_block(row);
    }
}

fn change_tab(model: &mut Model, touched: &mut Touched, n: u8, edit: impl FnOnce(&mut Tab)) {
    touched.tabs.insert(tab(n));
    if let Some(row) = self::edit(&model.tabs, &tab(n), edit) {
        model.put_tab(row);
    }
}

fn change_session(
    model: &mut Model,
    touched: &mut Touched,
    n: u8,
    edit: impl FnOnce(&mut Session),
) {
    touched.sessions.insert(session(n));
    if let Some(row) = self::edit(&model.sessions, &session(n), edit) {
        model.put_session(row);
    }
}

fn do_harm(model: &mut Model, touched: &mut Touched, harm: Harm) -> Option<()> {
    match harm {
        Harm::DropSession(n) => {
            touched.sessions.insert(session(n));
            model.drop_session(&session(n));
        }
        Harm::DropTab(n) => {
            touched.tabs.insert(tab(n));
            model.drop_tab(&tab(n));
        }
        Harm::DropBlock(n) => {
            touched.blocks.insert(block(n));
            model.drop_block(&block(n));
        }
        Harm::Block(n, harm) => change_block(model, touched, n, |b| harm_block(b, harm)),
        Harm::Claim(n, n_id, of) => {
            let (creator, id) = name(n_id)?;
            change_block(model, touched, n, |b| b.external = Some(id.clone()));
            touched.externals.insert((creator, id));
            let external = claim(n_id, of?)?;
            model.put_external(&Arc::new(external));
        }
        Harm::Fill(n, blocks) => {
            let layout = layout(&blocks)?;
            change_tab(model, touched, n, |t| t.layout = layout);
        }
        Harm::MoveTab(n, to) => change_tab(model, touched, n, |t| t.session = session(to)),
        Harm::Order(n, tabs) => change_session(model, touched, n, |s| {
            s.tabs = tabs.into_iter().map(tab).collect();
        }),
        Harm::Named(n, taken) => change_session(model, touched, n, |s| {
            s.name = if taken { "one" } else { "intake" }.to_owned();
        }),
        Harm::Ephemeral(n) => change_session(model, touched, n, |s| {
            s.lifetime = SessionLifetime::Ephemeral;
        }),
        Harm::Close(n, target) => {
            let close = close(n, target);
            touched.closes.insert(close.close);
            model.put_close(Arc::new(close));
        }
        Harm::Stop(n, run, over) => {
            let mut run = a_run(run);
            if over {
                run.state = RunState::Ended;
            }
            let stop = stop(n, run)?;
            touched.stops.insert((stop.block, stop.run.id));
            model.put_stop(Arc::new(stop));
        }
        Harm::Owe(n, far) => {
            let owed = owed(n, if far { FAR } else { HOST });
            touched.owed.insert((owed.host, owed.block));
            model.put_owed(Arc::new(owed));
        }
    }
    Some(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn it_finds_what_the_full_check_finds(harms in prop::collection::vec(harm(), 1..5)) {
        let Some(before) = sound() else {
            return Err(TestCaseError::fail("the base model is sound"));
        };
        let (mut model, mut touched) = (before.clone(), Touched::default());
        for harm in harms {
            // A harm that names nothing real does nothing.
            let _ = do_harm(&mut model, &mut touched, harm);
        }
        model.assert_checked(&model.check_touched(&before, &touched));
    }
}

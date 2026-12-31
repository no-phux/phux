//! Small valid records, and random layouts.

use std::collections::BTreeSet;

use phux_core::block::{
    ActsFor, Alias, Attribution, Axis, Block, BlockKey, BlockRef, Detached, EndsWith, Evidence,
    Extra, Facts, FlavorRef, Home, HostKey, Kept, LayoutNode, Model, OnEnd, Open, Party, Reach,
    Rows, Session, Share, Stack, Tab, TabKey, Why,
};
use phux_core::{Attrs, PrincipalId, Revision, SessionKey, SessionLifetime, Stamp};
use proptest::prelude::*;
use serde_json::json;

pub const HOST: HostKey = HostKey::from_bytes([0xaa; 16]);
pub const FAR: HostKey = HostKey::from_bytes([0xbb; 16]);
pub const INTAKE: SessionKey = SessionKey::from_bytes([0; 16]);

pub const fn block_key(n: u8) -> BlockKey {
    BlockKey::from_bytes([n; 16])
}

pub const fn tab_key(n: u8) -> TabKey {
    TabKey::from_bytes([n; 16])
}

pub const fn session_key(n: u8) -> SessionKey {
    SessionKey::from_bytes([n; 16])
}

pub const fn here(n: u8) -> BlockRef {
    BlockRef {
        host: HOST,
        block: block_key(n),
    }
}

pub fn share(part: u16) -> Share {
    Share::new(part).unwrap()
}

pub fn party(party: Party, evidence: Evidence) -> Attribution {
    Attribution {
        party: party.into(),
        evidence: evidence.into(),
        label: None,
    }
}

pub fn acts_for(n: u8) -> Open<ActsFor> {
    let who = party(Party::Block(here(n)), Evidence::Issued);
    ActsFor::One(Box::new(who.into())).into()
}

pub fn detached(why: Why) -> Detached {
    Detached {
        why: why.into(),
        since: Stamp(1),
    }
}

pub const FACTS: Facts = Facts {
    placeable: true,
    needs_binding: false,
    can_be_bound_to: true,
    can_run_again: true,
    controllable: true,
    ends_with: EndsWith::Server,
    holds_server: true,
    converses: false,
};

/// Block `n`, in session 1, detached.
pub fn block(n: u8) -> Block {
    Block {
        key: block_key(n),
        alias: Alias(u32::from(n)),
        session: session_key(1),
        home: Home::Here,
        borrowed: false,
        facts: FACTS.into(),
        made_by: FlavorRef {
            creator: "acme.board".parse().unwrap(),
            flavor: "wide".parse().unwrap(),
            from: None,
            base: None,
        }
        .into(),
        name: None,
        tags: BTreeSet::new(),
        notices: Open::default(),
        detached: Some(detached(Why::NotPlaced).into()),
        bound_to: None,
        runs_in: None,
        started_by: party(
            Party::Principal(PrincipalId::Owner.into()),
            Evidence::Issued,
        )
        .into(),
        acts_for: ActsFor::Unknown.into(),
        chosen: Kept::default(),
        reach: Reach::Granted,
        created: Stamp(1),
        on_end: OnEnd::Remove,
        run: None,
        external: None,
        needs: BTreeSet::new(),
        revision: Revision::FIRST,
        extra: Extra::new(),
    }
}

/// Session `n` with no tabs.
pub fn session(n: u8) -> Session {
    Session {
        key: session_key(n),
        name: format!("session {n}"),
        lifetime: SessionLifetime::Persistent,
        awaiting: false,
        place: None,
        notices: Open::default(),
        tabs: Vec::new(),
        view: 0,
        attrs: Attrs::default().into(),
        created: Stamp(1),
        needs: BTreeSet::new(),
        revision: Revision::FIRST,
        extra: Extra::new(),
    }
}

/// Tab `n` of session 1.
pub const fn tab(n: u8, layout: LayoutNode<Stack>) -> Tab {
    Tab {
        key: tab_key(n),
        session: session_key(1),
        name: None,
        locked: false,
        layout,
        needs: BTreeSet::new(),
        revision: Revision::FIRST,
        extra: Extra::new(),
    }
}

/// A host whose session 1 has one tab per layout, numbered from 1, holding
/// exactly the blocks they name, and `loose` detached.
pub fn rows(layouts: Vec<LayoutNode<Stack>>, loose: &[u8]) -> Rows {
    let mut rows = Model::new(HOST, INTAKE, Stamp(1)).into_rows();
    rows.next_alias = Alias(1000);
    rows.blocks = loose.iter().map(|n| block(*n)).collect();
    let mut owner = session(1);
    for (n, layout) in (1..).zip(layouts) {
        owner.tabs.push(tab_key(n));
        for key in layout.blocks() {
            let mut placed = block(key.as_bytes()[0]);
            placed.detached = None;
            rows.blocks.push(placed);
        }
        rows.tabs.push(tab(n, layout));
    }
    rows.sessions.push(owner);
    rows
}

pub fn block_mut(rows: &mut Rows, n: u8) -> &mut Block {
    let found = rows.blocks.iter_mut().find(|b| b.key == block_key(n));
    found.unwrap()
}

pub fn load(rows: Rows) -> Model {
    Model::load(rows).unwrap()
}

pub fn leaf(n: u8) -> LayoutNode<Stack> {
    LayoutNode::Leaf(block_key(n).into())
}

pub fn stack(blocks: &[u8], front: u16) -> LayoutNode<Stack> {
    let blocks = blocks.iter().map(|n| block_key(*n)).collect();
    LayoutNode::Leaf(Stack::new(blocks, front).unwrap())
}

/// Side by side, `part` of 10,000 to `first`.
pub fn row(part: u16, first: LayoutNode<Stack>, second: LayoutNode<Stack>) -> LayoutNode<Stack> {
    LayoutNode::split(Axis::Row, share(part), first, second)
}

/// One above the other, `part` of 10,000 to `first`.
pub fn column(part: u16, first: LayoutNode<Stack>, second: LayoutNode<Stack>) -> LayoutNode<Stack> {
    LayoutNode::split(Axis::Column, share(part), first, second)
}

/// Deepest nesting [`layouts`] makes.
pub const RANDOM_DEPTH: u32 = 6;

/// Random layouts whose blocks are numbered from 1 in reading order. Every
/// split and stack carries an unknown field that no other one has.
pub fn layouts() -> impl Strategy<Value = LayoutNode<Stack>> {
    // Even fractions make edges meet across unrelated dividers.
    let part = prop_oneof![
        4 => prop::sample::select(vec![2500_u16, 3333, 5000, 6667, 7500]),
        1 => prop::sample::select(vec![1_u16, 9999]),
        1 => 1..Share::WHOLE,
    ];
    let axis = prop_oneof![Just(Axis::Row), Just(Axis::Column)];
    let spot = prop_oneof![4 => Just(1_u8), 1 => 2..4_u8];
    let leaf = (spot, any::<prop::sample::Index>()).prop_map(LayoutNode::Leaf);
    leaf.prop_recursive(RANDOM_DEPTH, 24, 2, move |inner| {
        (axis.clone(), part.clone(), inner.clone(), inner)
            .prop_map(|(axis, part, a, b)| LayoutNode::split(axis, share(part), a, b))
    })
    .prop_map(|shape| {
        let mut next = 0;
        let mut numbered = shape
            .filter_map(&mut |(count, front)| {
                let blocks: Vec<_> = (next + 1..=next + count).map(block_key).collect();
                next += count;
                let front = u16::try_from(front.index(blocks.len())).unwrap();
                let row = json!({"blocks": blocks, "front": front, "later": next});
                Some(serde_json::from_value(row).unwrap())
            })
            .unwrap();
        mark(&mut numbered, &mut 0);
        numbered
    })
}

fn mark(node: &mut LayoutNode<Stack>, next: &mut u32) {
    if let LayoutNode::Split(split) = node {
        *next += 1;
        split.extra.insert("later".to_owned(), json!(*next));
        mark(&mut split.first, next);
        mark(&mut split.second, next);
    }
}

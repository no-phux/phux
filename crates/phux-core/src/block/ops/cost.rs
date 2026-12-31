//! What a request looks at must not grow with the host.
//!
//! Counts the nodes of the model's maps a request visits, on a small host and
//! on one a hundred times larger. A clock would say the same less surely: this
//! gives the same number on every machine, and one forgotten walk over every
//! row fails it at once.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{Caller, Command, Given, Reply, apply};
use crate::activation::{SessionLifetime, Stamp};
use crate::block::facts::{EndsWith, Facts};
use crate::block::ids::{Alias, HostKey};
use crate::block::layout::{Axis, LayoutNode, Share, Side};
use crate::block::map::steps;
use crate::block::model::Model;
use crate::block::names::FlavorRef;
use crate::block::party::Reach;
use crate::block::record::{OnEnd, Why};
use crate::block::request::{Apart, Filled, NewBlock, NewStack, NewTab, Op, PlaceAt, StartNow};
use crate::block::run::{CloseTarget, Outcome};
use crate::block::stored::{read_row, write_row};
use crate::keys::{
    BlockKey, CreatorGeneration, InstanceId, OperationId, SequentialKeys, SessionKey, encode_base32,
};
use crate::session::Attrs;

type Failed = Box<dyn Error>;

const FACTS: Facts = Facts {
    can_be_bound_to: true,
    can_run_again: true,
    ends_with: EndsWith::Server,
    ..Facts::UNSEEN
};

struct Host {
    model: Model,
    keys: SequentialKeys,
    sent: u128,
}

/// Two blocks of the last session, in one tab, and one of the first.
struct Placed {
    session: SessionKey,
    a: BlockKey,
    b: BlockKey,
    far: BlockKey,
}

fn new_block() -> Result<NewBlock, Failed> {
    Ok(NewBlock {
        key: None,
        made_by: FlavorRef {
            creator: "acme.local".parse()?,
            flavor: "plain".parse()?,
            from: None,
            base: None,
        },
        name: Some("block".to_owned()),
        options_digest: [0; 32],
        on_end: OnEnd::Remove,
        bound_to: None,
        runs_in: None,
        acts_for: None,
        parent: None,
        reach: Reach::Granted,
        external: None,
        borrow: false,
        start: StartNow::Yes,
        notices: None,
    })
}

impl Host {
    /// Carry out one request; its answer and the nodes it visited.
    fn send(&mut self, op: Op) -> Result<(Reply, u64), Failed> {
        self.sent += 1;
        let caller = Caller::server();
        let generation = BTreeSet::from([CreatorGeneration::FIRST]);
        let new = super::new_blocks(&op);
        let filled = vec![
            Filled {
                facts: FACTS,
                started_by: caller.attribution(),
            };
            new
        ];
        let given = Given {
            server: InstanceId::from_bytes([1; 16]),
            creators: &BTreeMap::from([("acme.local".parse()?, generation)]),
            filled: &filled,
            may: &|_, _| true,
        };
        let operation = OperationId::from_bytes(self.sent.to_be_bytes());
        let command = Command { operation, op };
        let now = Stamp(u64::try_from(self.sent)?);
        let before = steps();
        let applied = apply(&self.model, &command, &given, &caller, now, &mut self.keys)?;
        self.model.commit(&applied.transition);
        Ok((applied.reply, steps() - before))
    }

    fn open(&mut self, new: NewBlock, at: PlaceAt) -> Result<BlockKey, Failed> {
        let block = Box::new(new);
        let (reply, _) = self.send(Op::Open {
            block,
            at,
            on: None,
        })?;
        let opened = reply.blocks.first().ok_or("nothing opened")?;
        Ok(opened.block)
    }
}

/// One session of a tab with four blocks, and one more bound to the first.
fn one_session() -> Result<(Host, Placed), Failed> {
    let intake = SessionKey::from_bytes([0xee; 16]);
    let mut host = Host {
        model: Model::new(HostKey::from_bytes([0xaa; 16]), intake, Stamp(1)),
        keys: SequentialKeys::new(*b"blockkey"),
        sent: 0,
    };
    let leaf = || -> Result<_, Failed> {
        let blocks = vec![new_block()?];
        Ok(LayoutNode::Leaf(NewStack { blocks, front: 0 }))
    };
    let row = |first, second| LayoutNode::split(Axis::Row, Share::HALF, first, second);
    let layout = row(row(leaf()?, leaf()?), row(leaf()?, leaf()?));
    let tab = NewTab {
        name: None,
        locked: true,
        layout,
    };
    let (made, _) = host.send(Op::SessionCreate {
        name: "session".to_owned(),
        lifetime: SessionLifetime::Persistent,
        attrs: Attrs::default(),
        tabs: vec![tab],
    })?;
    let session = made.session.ok_or("no session")?;
    let [a, b, ..] = made.blocks[..] else {
        return Err("four blocks".into());
    };
    let (a, b) = (a.block, b.block);
    let bound = NewBlock {
        bound_to: Some(a),
        ..new_block()?
    };
    let why = Why::ShownWith { block: a };
    host.open(bound, PlaceAt::Detached { session, why })?;
    let placed = Placed {
        session,
        a,
        b,
        far: a,
    };
    Ok((host, placed))
}

/// A row as copy `n` of its session has it, every key in it changed alike.
fn copy<T: Serialize + DeserializeOwned>(row: &T, keys: &[[u8; 16]], n: u32) -> Result<T, Failed> {
    let mut text = write_row(row)?;
    for key in keys {
        let new = encode_base32(&copied(*key, n));
        text = text.replace(&encode_base32(key), &new);
    }
    Ok(read_row(&text)?)
}

fn copied(mut key: [u8; 16], n: u32) -> [u8; 16] {
    key[..4].copy_from_slice(&n.to_be_bytes());
    key
}

/// The same session `sessions` times.
fn host(sessions: u32) -> Result<(Host, Placed), Failed> {
    let (mut host, one) = one_session()?;
    let rows = host.model.clone().into_rows();
    let intake = rows.intake;
    let mut all = Model::new(rows.host, intake, Stamp(1)).into_rows();
    let named: Vec<_> = rows
        .sessions
        .iter()
        .filter(|row| row.key != intake)
        .collect();
    let mut keys: Vec<_> = named.iter().map(|row| *row.key.as_bytes()).collect();
    keys.extend(rows.tabs.iter().map(|row| *row.key.as_bytes()));
    keys.extend(rows.blocks.iter().map(|row| *row.key.as_bytes()));
    let mut next = Alias(1);
    for n in 0..sessions {
        for row in &named {
            let mut row = copy(*row, &keys, n)?;
            row.name = format!("session {n}");
            all.sessions.push(row);
        }
        for row in &rows.tabs {
            all.tabs.push(copy(row, &keys, n)?);
        }
        for row in &rows.blocks {
            let mut row = copy(row, &keys, n)?;
            row.alias = next;
            next = Alias(next.0 + 1);
            all.blocks.push(row);
        }
    }
    all.next_alias = next;
    host.model = Model::load(all).map_err(|broken| format!("{broken:?}"))?;
    let last = |key: BlockKey| BlockKey::from_bytes(copied(*key.as_bytes(), sessions - 1));
    let placed = Placed {
        session: SessionKey::from_bytes(copied(*one.session.as_bytes(), sessions - 1)),
        a: last(one.a),
        b: last(one.b),
        far: BlockKey::from_bytes(copied(*one.a.as_bytes(), 0)),
    };
    Ok((host, placed))
}

const fn beside(block: BlockKey) -> PlaceAt {
    PlaceAt::Beside {
        block,
        side: Side::Right,
        share: None,
    }
}

const fn close(target: CloseTarget, undo_for_ms: u32) -> Op {
    Op::Close {
        target,
        undo_for_ms,
        only_if_empty: false,
        force: false,
    }
}

/// What each kind of request visits on a host of so many sessions.
fn costs(sessions: u32) -> Result<Vec<(&'static str, u64)>, Failed> {
    let (mut host, Placed { session, a, b, far }) = host(sessions)?;
    let tab = host.model.tab_of(a).ok_or("a is in a tab")?.key;
    let name = Some("new".to_owned());
    let new_tab = PlaceAt::NewTab {
        session,
        index: None,
        name: None,
    };
    let open = Op::Open {
        block: Box::new(new_block()?),
        at: beside(a),
        on: None,
    };
    let run = |host: &Host, block| {
        let block = host.model.block(block);
        block.and_then(|block| block.run.as_ref()).map(|run| run.id)
    };
    let started = Op::RunStarted {
        block: b,
        run: run(&host, b).ok_or("b has a run")?,
        generation: CreatorGeneration::FIRST,
        proc: None,
    };
    let ended = Op::RunEnded {
        block: far,
        run: run(&host, far).ok_or("far has a run")?,
        outcome: Outcome::Exited { code: 0 },
        why: None,
    };
    let share = Share::new(3000)?;
    let requests = [
        (
            "rename",
            Op::BlockRename {
                block: b,
                name,
                apart: None,
            },
        ),
        (
            "name apart",
            Op::BlockRename {
                block: far,
                name: Some("new".to_owned()),
                apart: Some(Apart::default()),
            },
        ),
        ("open", open),
        (
            "place",
            Op::Place {
                block: b,
                at: new_tab,
            },
        ),
        (
            "place in another session",
            Op::Place {
                block: a,
                at: beside(far),
            },
        ),
        (
            "divider",
            Op::SetDivider {
                between: (a, far),
                share,
            },
        ),
        ("close", close(CloseTarget::Block(b), 5000)),
        ("undo a close", Op::UndoClose { close: None }),
        (
            "rename a session",
            Op::SessionRename {
                session,
                name: "x".to_owned(),
            },
        ),
        ("unlock", Op::TabLock { tab, locked: false }),
        ("close a tab", close(CloseTarget::Tab(tab), 0)),
        ("report a start", started),
        ("report an end", ended),
        ("close a session", close(CloseTarget::Session(session), 0)),
    ];
    let mut costs = Vec::new();
    for (name, op) in requests {
        let (_, steps) = host.send(op).map_err(|why| format!("{name}: {why}"))?;
        costs.push((name, steps));
        if name == "divider" {
            let original = OperationId::from_bytes(host.sent.to_be_bytes());
            let (_, steps) = host.send(Op::Undo { original })?;
            costs.push(("undo", steps));
        }
    }
    Ok(costs)
}

#[test]
fn a_request_costs_what_it_touches_whatever_the_size_of_the_host() -> Result<(), Failed> {
    let (small, large) = (costs(10)?, costs(1000)?);
    for ((name, small), (_, large)) in small.into_iter().zip(large) {
        // A hundred times the rows makes each way down a map about seven
        // levels longer, so everything about doubles. One walk over every
        // session, the shortest there is, adds a thousand nodes.
        assert!(
            large < small * 5 / 2 + 400,
            "{name} visits {small} nodes on a small host and {large} on a large one"
        );
    }
    Ok(())
}

/// A tab of `blocks` blocks, halved again and again.
fn wide(blocks: usize) -> Result<LayoutNode<NewStack>, Failed> {
    if blocks == 1 {
        let blocks = vec![new_block()?];
        return Ok(LayoutNode::Leaf(NewStack { blocks, front: 0 }));
    }
    let half = blocks / 2;
    let (first, second) = (wide(half)?, wide(blocks - half)?);
    Ok(LayoutNode::split(Axis::Column, Share::HALF, first, second))
}

/// What opening and closing one tab of `blocks` blocks visits.
fn wide_costs(blocks: usize) -> Result<Vec<(&'static str, u64)>, Failed> {
    let (mut host, Placed { session, .. }) = host(2)?;
    let mut open = || -> Result<_, Failed> {
        let tab = NewTab {
            name: None,
            locked: false,
            layout: wide(blocks)?,
        };
        let (made, steps) = host.send(Op::TabOpen {
            session,
            index: None,
            tab,
        })?;
        let tab = *made.tabs.first().ok_or("a tab")?;
        Ok((tab, steps))
    };
    let (tab, opened) = open()?;
    open()?;
    let (_, asked) = host.send(close(CloseTarget::Tab(tab), 5000))?;
    let (_, closed) = host.send(close(CloseTarget::Tab(tab), 0))?;
    let (_, ended) = host.send(close(CloseTarget::Session(session), 0))?;
    Ok(vec![
        ("opening a wide tab", opened),
        ("asking to close it", asked),
        ("closing it", closed),
        ("closing its session", ended),
    ])
}

/// What a chain of `blocks` blocks, each bound to the last, visits.
fn chain_costs(blocks: usize) -> Result<Vec<(&'static str, u64)>, Failed> {
    let (
        mut host,
        Placed {
            session, b, far, ..
        },
    ) = host(2)?;
    let mut last = b;
    for _ in 1..blocks {
        let bound = NewBlock {
            bound_to: Some(last),
            ..new_block()?
        };
        let why = Why::NotPlaced;
        last = host.open(bound, PlaceAt::Detached { session, why })?;
    }
    let at = beside(far);
    let (_, moved) = host.send(Op::Place { block: b, at })?;
    let (_, closed) = host.send(close(CloseTarget::Block(b), 0))?;
    Ok(vec![("moving a chain", moved), ("closing it", closed)])
}

#[test]
fn a_large_tab_or_chain_costs_no_more_a_block_than_a_small_one() -> Result<(), Failed> {
    let wide = (wide_costs(40)?, wide_costs(400)?, 10);
    let chain = (chain_costs(8)?, chain_costs(64)?, 8);
    for (small, large, times) in [wide, chain] {
        for ((name, small), (_, large)) in small.into_iter().zip(large) {
            // Ways down a map get a little longer too. Anything done to all
            // of it once for each block grows by the square.
            assert!(
                large < 2 * times * small,
                "{name}: {times} times the blocks visit {large} nodes, not {small}"
            );
        }
    }
    Ok(())
}

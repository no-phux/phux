//! What one request costs on hosts of 50, 500 and 5,000 blocks.
//!
//! `cargo bench -p phux-core --bench block_requests`. Each number is the
//! median time to apply and commit one request, in microseconds. A session
//! has 25 blocks: 20 in four tabs, and five agents bound to one of those and
//! drawn in its spot. The cost should follow what a request touches, so a
//! row should read about the same across. Wall time is for people; what
//! guards it in CI is `block/ops/cost.rs`, which counts steps.

#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a benchmark"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use phux_core::block::{
    ActsFor, Alias, Axis, Block, BlockKey, Caller, Chosen, CloseTarget, Command, CreatorGeneration,
    CreatorName, Detached, EndsWith, Extra, Facts, Filled, FlavorRef, Given, Home, HostKey,
    LayoutNode, Model, NewBlock, OnEnd, Op, Open, PlaceAt, Reach, Run, RunId, RunState, Session,
    Share, Side, StartNow, Tab, TabKey, Why, apply,
};
use phux_core::{
    Attrs, InstanceId, OperationId, Revision, SequentialKeys, SessionKey, SessionLifetime, Stamp,
};

const HOST: HostKey = HostKey::from_bytes([0xaa; 16]);
const INTAKE: SessionKey = SessionKey::from_bytes([0xee; 16]);
const SERVER: InstanceId = InstanceId::from_bytes([1; 16]);
const PER_SESSION: usize = 25;
const SAMPLES: usize = 201;

const FACTS: Facts = Facts {
    placeable: true,
    needs_binding: false,
    can_be_bound_to: true,
    can_run_again: true,
    controllable: true,
    ends_with: EndsWith::Server,
    holds_server: true,
    converses: false,
};

/// Spread out like random keys, the same in every run.
fn bytes(kind: u8, n: usize) -> [u8; 16] {
    let mixed = (n as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut out = [kind; 16];
    out[..8].copy_from_slice(&mixed.to_be_bytes());
    out
}

fn block_key(n: usize) -> BlockKey {
    BlockKey::from_bytes(bytes(1, n))
}

fn made_by() -> FlavorRef {
    FlavorRef {
        creator: "acme.local".parse().unwrap(),
        flavor: "plain".parse().unwrap(),
        from: None,
        base: None,
    }
}

fn block(n: usize, session: SessionKey, host: Option<BlockKey>) -> Block {
    let shown = |block| {
        let why = Why::ShownWith { block }.into();
        let since = Stamp(1);
        Detached { why, since }.into()
    };
    let run = Run {
        id: RunId::FIRST,
        server: SERVER,
        generation: CreatorGeneration::FIRST,
        state: RunState::Running,
        started: Stamp(1),
        ended: None,
        outcome: None,
        proc: None,
        stop: None,
        why: None,
    };
    Block {
        key: block_key(n),
        alias: Alias(u32::try_from(n).unwrap()),
        session,
        home: Home::Here,
        borrowed: false,
        facts: FACTS.into(),
        made_by: made_by().into(),
        name: Some(format!("block {n}")),
        tags: BTreeSet::new(),
        notices: Open::default(),
        detached: host.map(shown),
        bound_to: host,
        runs_in: None,
        started_by: Caller::server().attribution().into(),
        acts_for: ActsFor::Unknown.into(),
        chosen: Chosen::default().into(),
        reach: Reach::Granted,
        created: Stamp(1),
        on_end: OnEnd::Remove,
        run: Some(run.into()),
        external: None,
        needs: BTreeSet::new(),
        revision: Revision::FIRST,
        extra: Extra::new(),
    }
}

fn host_of(blocks: usize) -> Model {
    let mut rows = Model::new(HOST, INTAKE, Stamp(1)).into_rows();
    rows.next_alias = Alias(1_000_000);
    for s in 0..blocks / PER_SESSION {
        let key = SessionKey::from_bytes(bytes(2, s));
        let first = s * PER_SESSION;
        let mut tabs = Vec::new();
        for t in 0..4 {
            let start = first + t * 5;
            let leaf = |n| LayoutNode::Leaf(block_key(n).into());
            let layout = (start + 1..start + 5).fold(leaf(start), |tree, n| {
                LayoutNode::split(Axis::Row, Share::HALF, tree, leaf(n))
            });
            let tab = TabKey::from_bytes(bytes(3, s * 4 + t));
            tabs.push(tab);
            rows.tabs.push(Tab {
                key: tab,
                session: key,
                name: None,
                locked: false,
                layout,
                needs: BTreeSet::new(),
                revision: Revision::FIRST,
                extra: Extra::new(),
            });
        }
        let host = |n: usize| (n >= 20).then(|| block_key(first + n - 20));
        rows.blocks
            .extend((0..PER_SESSION).map(|n| block(first + n, key, host(n))));
        rows.sessions.push(Session {
            key,
            name: format!("session {s}"),
            lifetime: SessionLifetime::Persistent,
            awaiting: false,
            place: None,
            notices: Open::default(),
            tabs,
            view: 0,
            attrs: Attrs::default().into(),
            created: Stamp(1),
            needs: BTreeSet::new(),
            revision: Revision::FIRST,
            extra: Extra::new(),
        });
    }
    Model::load(rows).unwrap()
}

struct Host {
    model: Model,
    creators: BTreeMap<CreatorName, BTreeSet<CreatorGeneration>>,
    keys: SequentialKeys,
    operations: usize,
}

impl Host {
    /// Apply and commit one request; how long that took, in microseconds.
    fn send(&mut self, op: Op) -> f64 {
        self.operations += 1;
        let filled = [Filled {
            facts: FACTS,
            started_by: Caller::server().attribution(),
        }];
        let new = usize::from(matches!(op, Op::Open { .. }));
        let operation = OperationId::from_bytes(bytes(9, self.operations));
        let command = Command { operation, op };
        let start = Instant::now();
        let given = Given {
            server: SERVER,
            creators: &self.creators,
            filled: &filled[..new],
            may: &|_, _| true,
        };
        let now = Stamp(1000 + self.operations as u64);
        let caller = Caller::server();
        let applied = apply(&self.model, &command, &given, &caller, now, &mut self.keys);
        self.model.commit(&applied.unwrap().transition);
        start.elapsed().as_secs_f64() * 1e6
    }
}

fn open(at: PlaceAt) -> Op {
    let block = NewBlock {
        key: None,
        made_by: made_by(),
        name: None,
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
    };
    Op::Open {
        block: Box::new(block),
        at,
        on: None,
    }
}

const fn close(block: BlockKey, undo_for_ms: u32) -> Op {
    Op::Close {
        target: CloseTarget::Block(block),
        undo_for_ms,
        only_if_empty: false,
        force: false,
    }
}

/// A placed block of session `sample`, a different one each time.
fn placed(blocks: usize, sample: usize, n: usize) -> BlockKey {
    let sessions = blocks / PER_SESSION;
    block_key((sample * 7 % sessions) * PER_SESSION + n)
}

type Request = (&'static str, fn(usize, usize) -> Vec<Op>);

/// Each request, last in a list whose others only set it up or clean up.
const REQUESTS: &[Request] = &[
    ("rename", |blocks, n| {
        let name = Some(format!("name {n}"));
        vec![Op::BlockRename {
            block: placed(blocks, n, 5),
            name,
            apart: None,
        }]
    }),
    ("open beside", |blocks, n| {
        let at = PlaceAt::Beside {
            block: placed(blocks, n, n % 20),
            side: Side::Right,
            share: None,
        };
        vec![open(at)]
    }),
    ("place", |blocks, n| {
        let at = PlaceAt::Beside {
            block: placed(blocks, n, 10 + n % 2 * 5),
            side: Side::Below,
            share: None,
        };
        vec![Op::Place {
            block: placed(blocks, n, 6),
            at,
        }]
    }),
    ("divider", |blocks, n| {
        let between = (placed(blocks, n, 10), placed(blocks, n, 11));
        let share = Share::new(u16::try_from(1 + n).unwrap()).unwrap();
        vec![Op::SetDivider { between, share }]
    }),
    ("close, undoable", |blocks, n| {
        let block = placed(blocks, n, 1);
        vec![Op::UndoClose { close: None }, close(block, 5000)]
    }),
    ("undo close", |blocks, n| {
        let block = placed(blocks, n, 1);
        vec![close(block, 5000), Op::UndoClose { close: None }]
    }),
    ("open and close", |blocks, n| {
        let block = placed(blocks, n, 2);
        let at = PlaceAt::Beside {
            block,
            side: Side::Left,
            share: None,
        };
        vec![open(at), close(block, 0)]
    }),
];

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn main() {
    let sizes = [50, 500, 5000];
    println!(
        "{:<18}{:>10}{:>10}{:>10}  us",
        "", sizes[0], sizes[1], sizes[2]
    );
    for (name, request) in REQUESTS {
        print!("{name:<18}");
        for blocks in sizes {
            let mut host = Host {
                model: host_of(blocks),
                creators: [(made_by().creator, [CreatorGeneration::FIRST].into())].into(),
                keys: SequentialKeys::new(*b"blockkey"),
                operations: 0,
            };
            if *name == "close, undoable" {
                host.send(close(placed(blocks, 1, 0), 5000));
            }
            let mut times = Vec::new();
            // Closing for good needs a block that is still there.
            let samples = if *name == "open and close" {
                (blocks / PER_SESSION).min(SAMPLES)
            } else {
                SAMPLES
            };
            for sample in 0..samples {
                let ops = request(blocks, sample);
                let last = ops.into_iter().map(|op| host.send(op)).last();
                times.extend(last);
            }
            print!("{:>10.1}", median(times));
        }
        println!();
    }
}

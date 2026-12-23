//! One host whose records change by core's own rules.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Applied, Block, BlockKey, Caller, Command, CreatorGeneration, CreatorName, EndsWith, Facts,
    Filled, FlavorRef, Given, HostKey, Model, NewBlock, NewStack, NewTab, OnEnd, Op, Reach,
    Refusal, StartNow, apply,
};
use phux_core::block::{BlockRef, LayoutNode};
use phux_core::{Attrs, FreshKeys, InstanceId, OperationId, SessionKey, SessionLifetime, Stamp};
use phux_server::edge2::{Commit, Followed, Live, Moment, Sent, Viewer};

pub const SERVER: InstanceId = InstanceId::from_bytes([9; 16]);

pub struct Keys(pub u32);

impl FreshKeys for Keys {
    fn fresh(&mut self) -> [u8; 16] {
        self.0 += 1;
        numbered(self.0)
    }
}

pub fn numbered(n: u32) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[12..].copy_from_slice(&n.to_be_bytes());
    bytes
}

pub fn creator() -> CreatorName {
    "acme.board".parse().unwrap()
}

pub struct Host {
    pub model: Model,
    pub live: Live,
    pub now: u64,
    keys: Keys,
    operations: u32,
    creators: BTreeMap<CreatorName, BTreeSet<CreatorGeneration>>,
    /// The block that asks, when that is not the server alone.
    pub asks: Option<BlockKey>,
}

/// What one request did, kept so that each viewer can be told.
pub struct Done {
    pub before: Model,
    pub op: Op,
    pub operation: OperationId,
    pub applied: Applied,
    pub at: Stamp,
    pub followed: Followed,
}

impl Host {
    pub fn new() -> Self {
        let host = HostKey::from_bytes([0xAA; 16]);
        let intake = SessionKey::from_bytes(numbered(1));
        Self {
            model: Model::new(host, intake, Stamp(1)),
            live: Live::default(),
            now: 1000,
            keys: Keys(1),
            operations: 0,
            creators: [(creator(), [CreatorGeneration(1)].into())].into(),
            asks: None,
        }
    }

    pub const fn moment(&self) -> Moment<'_> {
        Moment {
            model: &self.model,
            live: &self.live,
            server: SERVER,
        }
    }

    /// Carry out a request as the server itself, which core refuses nothing
    /// for want of permission.
    pub fn ask(&mut self, op: Op) -> Result<Done, Refusal> {
        self.operations += 1;
        let mut id = numbered(self.operations);
        id[0] = b'o';
        let operation = OperationId::from_bytes(id);
        let caller = self.caller();
        let filled = Filled {
            facts: FACTS,
            started_by: caller.attribution(),
        };
        let filled = vec![filled; new_blocks(&op)];
        let given = Given {
            server: SERVER,
            creators: &self.creators,
            filled: &filled,
            may: &|_, _| true,
            line1: false,
        };
        let command = Command { operation, op };
        let at = Stamp(self.now);
        let applied = apply(&self.model, &command, &given, &caller, at, &mut self.keys)?;
        let before = self.model.clone();
        self.model.commit(&applied.transition);
        let mut done = Done {
            before,
            op: command.op,
            operation,
            applied,
            at,
            followed: Followed::default(),
        };
        done.followed = self.live.follow(&done.commit(&self.model));
        Ok(done)
    }
}

impl Done {
    /// What a viewer is told of it.
    pub fn told(&self, host: &Host, viewer: &Viewer<'_>) -> Sent {
        let commit = self.commit(&host.model);
        commit.events(&host.live, &self.followed, viewer).unwrap()
    }

    pub const fn commit<'a>(&'a self, after: &'a Model) -> Commit<'a> {
        Commit {
            before: &self.before,
            after,
            op: &self.op,
            operation: Some(self.operation),
            transition: &self.applied.transition,
            at: self.at,
        }
    }
}

pub const FACTS: Facts = Facts {
    placeable: true,
    needs_binding: false,
    can_be_bound_to: true,
    can_run_again: true,
    controllable: true,
    ends_with: EndsWith::Creator,
    holds_server: false,
    converses: true,
};

impl Host {
    /// The server, for which core refuses nothing, and the block it asks for.
    fn caller(&self) -> Caller {
        let block = self.asks.and_then(|key| self.model.block(key));
        Caller {
            block: block.map(|block| BlockRef {
                host: self.model.host(),
                block: block.key,
            }),
            label: block.and_then(|block| block.name.clone()),
            ..Caller::server()
        }
    }
}

fn new_blocks(op: &Op) -> usize {
    match op {
        Op::SessionCreate { tabs, .. } => tabs.iter().map(in_tab).sum(),
        Op::TabOpen { tab, .. } => in_tab(tab),
        Op::Open { .. } => 1,
        _ => 0,
    }
}

fn in_tab(tab: &NewTab) -> usize {
    let stacks = tab.layout.leaves();
    stacks.iter().map(|stack| stack.blocks.len()).sum()
}

pub fn new_block(name: Option<&str>, reach: Reach, bound_to: Option<BlockKey>) -> NewBlock {
    NewBlock {
        key: None,
        made_by: FlavorRef {
            creator: creator(),
            flavor: "wide".parse().unwrap(),
            from: None,
            base: None,
        },
        name: name.map(str::to_owned),
        options_digest: [0; 32],
        on_end: OnEnd::Remove,
        bound_to,
        runs_in: None,
        acts_for: None,
        reach,
        external: None,
        borrow: false,
        start: StartNow::Yes,
    }
}

pub fn new_tab(name: &str, blocks: Vec<NewBlock>) -> NewTab {
    NewTab {
        name: Some(name.to_owned()),
        locked: false,
        layout: LayoutNode::Leaf(NewStack { blocks, front: 0 }),
    }
}

/// Whether a block is one a guest may see.
pub fn is_shared(block: &Block) -> bool {
    block.reach == Reach::Granted
}

/// Make a session with one tab, `main`, and a block for each reach.
pub fn session(host: &mut Host, name: &str, reaches: &[Reach]) -> (SessionKey, Vec<BlockKey>) {
    let blocks = reaches.iter().enumerate();
    let blocks = blocks.map(|(n, reach)| new_block(Some(&format!("{name}-{n}")), *reach, None));
    let done = host.ask(Op::SessionCreate {
        name: name.to_owned(),
        lifetime: SessionLifetime::Persistent,
        attrs: Attrs::default(),
        tabs: vec![new_tab("main", blocks.collect())],
    });
    let reply = done.unwrap().applied.reply;
    let opened = reply.blocks.iter().map(|opened| opened.block).collect();
    (reply.session.unwrap(), opened)
}

//! A host that applies and commits requests, and holds every one to what
//! must be true of any.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Alias, Applied, BlockKey, BlockRef, Caller, CloseTarget, Command, CreatorGeneration, Effect,
    EndsWith, Facts, Filled, Given, Model, NewBlock, NewStack, NewTab, OnEnd, Op, Outcome, PlaceAt,
    Reach, Receipt, Record, Refusal, Registered, RunId, Side, StartNow, TabKey, apply, read_row,
    write_row,
};
use phux_core::{
    Actor, Attrs, InstanceId, OperationId, SequentialKeys, SessionKey, SessionLifetime, Stamp, Verb,
};

use crate::support::{FACTS, FAR, HOST, INTAKE};

pub const SERVER: InstanceId = InstanceId::from_bytes([1; 16]);

/// A creator whose blocks run in the server's hands.
pub const LOCAL: &str = "acme.local";
/// One that announces what already exists elsewhere.
pub const OUTSIDE: &str = "acme.outside";

pub const OUTSIDE_FACTS: Facts = Facts {
    can_run_again: false,
    controllable: false,
    ends_with: EndsWith::Itself,
    holds_server: false,
    converses: false,
    ..FACTS
};

pub struct Host {
    pub model: Model,
    pub creators: BTreeMap<phux_core::block::CreatorName, BTreeSet<CreatorGeneration>>,
    pub now: u64,
    pub server: InstanceId,
    /// What the caller's grant refuses.
    pub forbidden: Vec<(Verb, Record)>,
    pub facts: Facts,
    /// The caller speaks 1.x.
    pub line1: bool,
    keys: SequentialKeys,
    operations: u128,
}

pub fn owner() -> Caller {
    Caller {
        actor: Actor::owner(),
        ..Caller::server()
    }
}

/// `block` calling, as confirmed.
pub fn from_block(block: BlockKey) -> Caller {
    Caller {
        block: Some(BlockRef { host: HOST, block }),
        label: Some("lead".to_owned()),
        ..owner()
    }
}

pub fn creator(name: &str, generation: u64) -> Caller {
    Caller {
        creator: Some(Registered {
            name: name.parse().unwrap(),
            generation: CreatorGeneration(generation),
        }),
        ..owner()
    }
}

pub fn new_block(creator: &str) -> NewBlock {
    NewBlock {
        key: None,
        made_by: phux_core::block::FlavorRef {
            creator: creator.parse().unwrap(),
            flavor: "plain".parse().unwrap(),
            from: None,
            base: None,
        },
        name: None,
        options_digest: [7; 32],
        on_end: OnEnd::Remove,
        bound_to: None,
        runs_in: None,
        acts_for: None,
        reach: Reach::Granted,
        external: None,
        borrow: false,
        start: StartNow::Yes,
    }
}

/// What an outside creator says about `id`, which is already running.
pub fn announced(id: &str) -> NewBlock {
    NewBlock {
        external: Some(id.parse().unwrap()),
        start: StartNow::AlreadyRunning,
        ..new_block(OUTSIDE)
    }
}

pub fn open(block: NewBlock, at: PlaceAt) -> Op {
    Op::Open {
        block: Box::new(block),
        at,
        on: None,
    }
}

pub const fn beside(block: BlockKey, side: Side) -> PlaceAt {
    PlaceAt::Beside {
        block,
        side,
        share: None,
    }
}

pub const fn detached(session: SessionKey) -> PlaceAt {
    PlaceAt::Detached {
        session,
        why: phux_core::block::Why::NotPlaced,
    }
}

pub const fn new_tab(session: SessionKey) -> PlaceAt {
    PlaceAt::NewTab {
        session,
        index: None,
        name: None,
    }
}

pub const fn close(target: CloseTarget, undo_for_ms: u32) -> Op {
    Op::Close {
        target,
        undo_for_ms,
        only_if_empty: false,
        force: false,
    }
}

pub const fn stack_of(blocks: Vec<NewBlock>, front: u16) -> phux_core::block::LayoutNode<NewStack> {
    phux_core::block::LayoutNode::Leaf(NewStack { blocks, front })
}

impl Host {
    pub fn new() -> Self {
        let creators =
            [LOCAL, OUTSIDE].map(|name| (name.parse().unwrap(), [CreatorGeneration(3)].into()));
        Self {
            model: Model::new(HOST, INTAKE, Stamp(1)),
            creators: creators.into(),
            now: 1000,
            server: SERVER,
            forbidden: Vec::new(),
            facts: FACTS,
            line1: false,
            keys: SequentialKeys::new(*b"blockkey"),
            operations: 0,
        }
    }

    pub const fn operation(&mut self) -> OperationId {
        self.operations += 1;
        OperationId::from_bytes(self.operations.to_be_bytes())
    }

    pub fn try_as(&mut self, caller: &Caller, op: Op) -> Result<Applied, Refusal> {
        let operation = self.operation();
        self.send(caller, &Command { operation, op })
    }

    /// Apply and commit one request.
    pub fn send(&mut self, caller: &Caller, command: &Command) -> Result<Applied, Refusal> {
        self.now += 1;
        let applied = self.apply(caller, command)?;
        self.model.commit(&applied.transition);
        // The store reads back what was written, and it is the same model.
        let rows = self.model.clone().into_rows();
        assert_eq!(Model::load(rows).as_ref(), Ok(&self.model));
        if let Some(receipt) = &applied.transition.receipt {
            let text = write_row(receipt).unwrap();
            assert_eq!(read_row::<Receipt>(&text).unwrap(), *receipt);
            // A retry changes nothing and hears the same.
            let again = self.apply(caller, command).unwrap();
            assert!(again.replayed && again.effects.is_empty());
            assert!(again.transition.deltas.is_empty());
            assert_eq!(again.reply, applied.reply);
        }
        Ok(applied)
    }

    fn apply(&mut self, caller: &Caller, command: &Command) -> Result<Applied, Refusal> {
        let count = match &command.op {
            Op::Open { .. } => 1,
            Op::TabOpen { tab, .. } => blocks_in(std::slice::from_ref(tab)),
            Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => blocks_in(tabs),
            _ => 0,
        };
        let filled = vec![
            Filled {
                facts: self.facts,
                started_by: caller.attribution(),
            };
            count
        ];
        let given = Given {
            server: self.server,
            creators: &self.creators,
            filled: &filled,
            line1: self.line1,
            may: &|verb, record| !self.forbidden.contains(&(verb, record.clone())),
        };
        let now = Stamp(self.now);
        apply(&self.model, command, &given, caller, now, &mut self.keys)
    }

    pub fn ok(&mut self, op: Op) -> Applied {
        self.try_as(&owner(), op).unwrap()
    }

    pub fn refused(&mut self, op: Op) -> Refusal {
        self.try_as(&owner(), op).unwrap_err()
    }

    pub fn report(&mut self, op: Op) -> Applied {
        self.try_as(&Caller::server(), op).unwrap()
    }

    pub fn session(
        &mut self,
        name: &str,
        lifetime: SessionLifetime,
        tabs: Vec<NewTab>,
    ) -> SessionKey {
        let made = self.ok(Op::SessionCreate {
            name: name.to_owned(),
            lifetime,
            attrs: Attrs::default(),
            tabs,
        });
        made.reply.session.unwrap()
    }

    pub fn work(&mut self) -> SessionKey {
        self.session("work", SessionLifetime::Persistent, Vec::new())
    }

    pub fn open(&mut self, block: NewBlock, at: PlaceAt) -> BlockKey {
        let opened = self.ok(open(block, at));
        opened.reply.blocks[0].block
    }

    /// A running block of the local creator.
    pub fn block(&mut self, at: PlaceAt) -> BlockKey {
        let key = self.open(new_block(LOCAL), at);
        self.started(key);
        key
    }

    pub fn started(&mut self, block: BlockKey) {
        let run = self.run(block);
        self.report(Op::RunStarted {
            block,
            run,
            generation: CreatorGeneration(3),
            proc: None,
        });
    }

    /// An agent an outside creator announced, bound to nothing.
    pub fn announce(&mut self, new: NewBlock, at: PlaceAt) -> BlockKey {
        let caller = creator(
            OUTSIDE,
            self.creators[&OUTSIDE.parse().unwrap()].last().unwrap().0,
        );
        let facts = std::mem::replace(&mut self.facts, OUTSIDE_FACTS);
        let made = self.try_as(&caller, open(new, at)).unwrap();
        self.facts = facts;
        made.reply.blocks[0].block
    }

    pub fn ended(&mut self, block: BlockKey, outcome: Outcome) -> Applied {
        let run = self.run(block);
        self.report(Op::RunEnded {
            block,
            run,
            outcome,
            why: None,
        })
    }

    pub fn run(&self, block: BlockKey) -> RunId {
        self.model.block(block).unwrap().run.as_ref().unwrap().id
    }

    pub fn tab(&self, block: BlockKey) -> TabKey {
        self.model.tab_of(block).unwrap().key
    }

    pub fn alias(&self, block: BlockKey) -> Alias {
        self.model.block(block).unwrap().alias
    }

    /// A block of another host, opened from here or only borrowed.
    pub fn remote(&mut self, borrow: bool, at: PlaceAt) -> BlockKey {
        let key = BlockKey::from_bytes([if borrow { 0xb1 } else { 0xb2 }; 16]);
        let block = NewBlock {
            key: Some(key),
            borrow,
            ..new_block(LOCAL)
        };
        self.ok(Op::Open {
            block: Box::new(block),
            at,
            on: Some(FAR),
        });
        key
    }

    /// `generation` is the only live registration of `name`.
    pub fn register(&mut self, name: &str, generation: u64) {
        let live = [CreatorGeneration(generation)].into();
        self.creators.insert(name.parse().unwrap(), live);
    }

    pub fn expire(&mut self, close: OperationId) -> Applied {
        self.now += 60_000;
        self.report(Op::CloseExpired { close })
    }
}

/// The blocks a list of effects stops.
pub fn stopped(applied: &Applied) -> Vec<BlockKey> {
    let stop = |effect: &Effect| match effect {
        Effect::Stop { block, .. } => Some(block.block),
        _ => None,
    };
    applied.effects.iter().filter_map(stop).collect()
}

fn blocks_in(tabs: &[NewTab]) -> usize {
    let leaves = tabs.iter().flat_map(|tab| tab.layout.leaves());
    leaves.map(|stack| stack.blocks.len()).sum()
}

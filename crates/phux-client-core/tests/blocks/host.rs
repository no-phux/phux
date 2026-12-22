//! A server: core's own model, what is true of its blocks now, and what it
//! tells the clients that watch a session.

use std::collections::BTreeMap;

use phux_client_core::blocks::{
    AskAnswer, At, BlockRead, Change, Closing, Done, Live, Made, Mirror, NotDone, Opening, Outcome,
    Own, Port, Read, Refused, Request, Rules, Update,
};
use phux_core::block::{
    BlockKey, BlockRef, Caller, Command, CreatorGeneration, EndsWith, Facts, Filled, FlavorRef,
    Given, HostKey, Model, NewBlock, NewTab, OnEnd, Op, Opaque, PlaceAt, Reach, Refusal,
    Registered, Side, StartNow, TabKey, Why, apply,
};
use phux_core::{
    Actor, Attrs, InstanceId, OperationId, SequentialKeys, SessionKey, SessionLifetime, Stamp,
};

pub const HOST: HostKey = HostKey::from_bytes([0xaa; 16]);
pub const FAR: HostKey = HostKey::from_bytes([0xbb; 16]);
pub const INTAKE: SessionKey = SessionKey::from_bytes([0; 16]);

/// A creator whose blocks the server runs.
pub const SHELL: &str = "phux.terminal";
/// One no client has heard of, whose blocks live elsewhere.
pub const OUTSIDE: &str = "acme.helper-bot";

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

pub struct Host {
    pub model: Model,
    pub server: InstanceId,
    pub now: u64,
    /// What is true of blocks now, and by session how often that changed.
    pub live: BTreeMap<BlockKey, Live>,
    pub counts: BTreeMap<SessionKey, u64>,
    /// Everything sent about each session, in order.
    pub sent: BTreeMap<SessionKey, Vec<Update>>,
    /// What it answered, and the options it was given.
    pub outcomes: Vec<Outcome>,
    pub options: Vec<Opaque>,
    creators:
        BTreeMap<phux_core::block::CreatorName, std::collections::BTreeSet<CreatorGeneration>>,
    keys: SequentialKeys,
    operations: u128,
}

pub fn new_block(creator: &str) -> NewBlock {
    NewBlock {
        key: None,
        made_by: FlavorRef {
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

/// An agent its own program announces. It has no terminal.
pub fn agent(id: &str) -> NewBlock {
    NewBlock {
        name: Some(id.to_owned()),
        external: Some(id.parse().unwrap()),
        start: StartNow::AlreadyRunning,
        ..new_block(OUTSIDE)
    }
}

pub fn open_op(block: NewBlock, at: PlaceAt) -> Op {
    let block = Box::new(block);
    Op::Open {
        block,
        at,
        on: None,
    }
}

/// What an app sends to open a shell.
pub fn shell() -> Opening {
    let options = Opaque {
        format: "terminal.launch/1".into(),
        bytes: vec![1, 2, 3].into(),
    };
    Opening::new(new_block(SHELL).made_by, options)
}

pub const fn here(block: BlockKey) -> BlockRef {
    BlockRef { host: HOST, block }
}

pub const fn new_tab(session: SessionKey) -> PlaceAt {
    PlaceAt::NewTab {
        session,
        index: None,
        name: None,
    }
}

pub const fn at(block: BlockKey, side: Side) -> PlaceAt {
    PlaceAt::Beside {
        block,
        side,
        share: None,
    }
}

pub const fn with(block: BlockKey) -> PlaceAt {
    PlaceAt::Stack { with: block }
}

pub const fn nowhere(session: SessionKey) -> PlaceAt {
    PlaceAt::Detached {
        session,
        why: Why::NotPlaced,
    }
}

impl Host {
    pub fn new() -> Self {
        let creators =
            [SHELL, OUTSIDE].map(|name| (name.parse().unwrap(), [CreatorGeneration(3)].into()));
        Self {
            model: Model::new(HOST, INTAKE, Stamp(1)),
            server: InstanceId::from_bytes([1; 16]),
            now: 1000,
            live: BTreeMap::new(),
            counts: BTreeMap::new(),
            sent: BTreeMap::new(),
            outcomes: Vec::new(),
            options: Vec::new(),
            creators: creators.into(),
            keys: SequentialKeys::new(*b"blockkey"),
            operations: 0,
        }
    }

    /// A session with one shell.
    pub fn with_shell() -> (Self, SessionKey, BlockKey) {
        let mut host = Self::new();
        let session = host.session("work");
        let shell = host.open(SHELL, new_tab(session));
        (host, session, shell)
    }

    pub fn session(&mut self, name: &str) -> SessionKey {
        let made = self.ask(Op::SessionCreate {
            name: name.to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Attrs::default(),
            tabs: Vec::new(),
        });
        made.unwrap().session.unwrap()
    }

    pub fn open(&mut self, creator: &str, at: PlaceAt) -> BlockKey {
        self.open_block(new_block(creator), at)
    }

    pub fn open_block(&mut self, block: NewBlock, at: PlaceAt) -> BlockKey {
        let made = self.ask(open_op(block, at));
        made.unwrap().blocks[0].block
    }

    /// Something only the server or a creator says.
    pub fn report(&mut self, op: Op) -> bool {
        let operation = self.operation();
        self.carry_out(&Caller::server(), operation, op).is_ok()
    }

    pub fn ask(&mut self, op: Op) -> Result<phux_core::block::Reply, Refusal> {
        let operation = self.operation();
        let mut caller = Caller {
            actor: Actor::owner(),
            ..Caller::server()
        };
        // Only its creator can say that something exists already.
        if let Op::Open { block, .. } = &op
            && block.start == StartNow::AlreadyRunning
        {
            caller.creator = Some(Registered {
                name: block.made_by.creator.clone(),
                generation: CreatorGeneration(3),
            });
        }
        self.carry_out(&caller, operation, op)
    }

    pub fn does(&mut self, request: Request) -> phux_core::block::Reply {
        self.ask(request.op().clone()).unwrap()
    }

    const fn operation(&mut self) -> OperationId {
        self.operations += 1;
        OperationId::from_bytes(self.operations.to_be_bytes())
    }

    fn carry_out(
        &mut self,
        caller: &Caller,
        operation: OperationId,
        op: Op,
    ) -> Result<phux_core::block::Reply, Refusal> {
        self.now += 1;
        let made = |tab: &NewTab| -> usize {
            let stacks = tab.layout.leaves().into_iter();
            stacks.map(|stack| stack.blocks.len()).sum()
        };
        let count = match &op {
            Op::Open { .. } => 1,
            Op::TabOpen { tab, .. } => made(tab),
            Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => {
                tabs.iter().map(made).sum()
            }
            _ => 0,
        };
        let mut facts = FACTS;
        if let Op::Open { block, .. } = &op
            && block.made_by.creator.as_str() == OUTSIDE
        {
            facts.controllable = false;
            facts.can_run_again = false;
            facts.converses = true;
            facts.ends_with = EndsWith::Itself;
        }
        let filled = vec![
            Filled {
                facts,
                started_by: caller.attribution(),
            };
            count
        ];
        let given = Given {
            server: self.server,
            creators: &self.creators,
            filled: &filled,
            line1: false,
            may: &|_, _| true,
        };
        let command = Command { operation, op };
        let now = Stamp(self.now);
        let applied = apply(&self.model, &command, &given, caller, now, &mut self.keys)?;
        let before = self.model.clone();
        self.model.commit(&applied.transition);
        self.tell_all(&before);
        Ok(applied.reply)
    }

    /// Tell whoever watches each session what a commit changed in it, worked
    /// out from how two reads of it differ.
    fn tell_all(&mut self, before: &Model) {
        let old = before.sessions().map(|session| session.key);
        let mut sessions: Vec<_> = old.chain(self.model.sessions().map(|s| s.key)).collect();
        sessions.sort_unstable();
        sessions.dedup();
        for session in sessions {
            let was = rows(before, session);
            let is = rows(&self.model, session);
            let (Some(was), Some(is)) = (was, is) else {
                if let Some(was) = rows(before, session) {
                    let at = At::View(was.session.view + 1);
                    self.send(session, at, vec![Change::SessionGone]);
                }
                continue;
            };
            let changes = differences(&was, &is);
            // A change nobody was told of would never be seen.
            let raised = is.session.view - was.session.view;
            assert_eq!(raised, u64::from(!changes.is_empty()), "{changes:?}");
            if raised == 0 {
                continue;
            }
            self.send(session, At::View(is.session.view), changes);
            let came = is.blocks.iter().map(|block| block.key);
            for key in came.filter(|key| was.blocks.iter().all(|old| old.key != *key)) {
                let known = self.live.get(&key).cloned().unwrap_or_default();
                self.tell_live(key, &Live::default(), &known);
            }
        }
        let model = &self.model;
        self.live.retain(|key, _| model.block(*key).is_some());
    }

    /// Something about a block that is not stored changed.
    pub fn now(&mut self, key: BlockKey, change: impl FnOnce(&mut Live)) {
        let was = self.live.get(&key).cloned().unwrap_or_default();
        let mut is = was.clone();
        change(&mut is);
        self.live.insert(key, is.clone());
        self.tell_live(key, &was, &is);
    }

    /// A change that is not of the kind this module keeps.
    pub fn something_else(&mut self, session: SessionKey) {
        let count = self.counts.entry(session).or_default();
        *count += 1;
        let at = At::Live(*count);
        self.send(session, at, Vec::new());
    }

    fn tell_live(&mut self, key: BlockKey, was: &Live, is: &Live) {
        let session = self.model.block(key).unwrap().session;
        let mut changes = Vec::new();
        if was.status != is.status {
            changes.push(Change::Status(key, is.status.clone()));
        }
        if was.size != is.size {
            changes.push(Change::Size(key, is.size.clone()));
        }
        if was.lease != is.lease {
            changes.push(Change::Lease(key, is.lease.clone()));
        }
        if was.down != is.down {
            changes.push(Change::Down(key, is.down.clone()));
        }
        for old in &was.asks {
            if is.asks.iter().all(|new| new.id != old.id) {
                changes.push(Change::AskOver(key, old.id.clone()));
            }
        }
        for new in &is.asks {
            if !was.asks.contains(new) {
                changes.push(Change::Ask(key, Box::new(new.clone())));
            }
        }
        for change in changes {
            let count = self.counts.entry(session).or_default();
            *count += 1;
            let at = At::Live(*count);
            self.send(session, at, vec![change]);
        }
    }

    fn send(&mut self, session: SessionKey, at: At, changes: Vec<Change>) {
        let server = self.server;
        let update = Update {
            server,
            at,
            changes,
        };
        self.sent.entry(session).or_default().push(update);
    }

    /// The whole session, now.
    pub fn read(&self, session: SessionKey) -> Option<Read> {
        let rows = rows(&self.model, session)?;
        let block = |block: phux_core::block::Block| BlockRead {
            live: self.live.get(&block.key).cloned().unwrap_or_default(),
            block,
        };
        Some(Read {
            host: HOST,
            server: self.server,
            view: rows.session.view,
            live: self.counts.get(&session).copied().unwrap_or_default(),
            session: rows.session,
            tabs: rows.tabs,
            blocks: rows.blocks.into_iter().map(block).collect(),
            closes: rows.closes,
        })
    }

    pub fn tab(&self, block: BlockKey) -> TabKey {
        self.model.tab_of(block).unwrap().key
    }

    /// A new server process on the same store.
    pub fn restart(&mut self) {
        let mut bytes = *self.server.as_bytes();
        bytes[0] += 1;
        self.server = InstanceId::from_bytes(bytes);
        self.live.clear();
        self.counts.clear();
        self.sent.clear();
    }
}

struct Rows {
    session: phux_core::block::Session,
    tabs: Vec<phux_core::block::Tab>,
    blocks: Vec<phux_core::block::Block>,
    closes: Vec<phux_core::block::PendingClose>,
}

fn rows(model: &Model, key: SessionKey) -> Option<Rows> {
    use phux_core::block::CloseTarget;
    let session = model.session(key)?.clone();
    let tabs = session.tabs.iter().map(|tab| model.tab(*tab).unwrap());
    let within = |target: CloseTarget| match target {
        CloseTarget::Session(session) => session == key,
        CloseTarget::Tab(tab) => model.tab(tab).is_some_and(|tab| tab.session == key),
        CloseTarget::Block(block) => model.block(block).is_some_and(|b| b.session == key),
    };
    Some(Rows {
        tabs: tabs.cloned().collect(),
        blocks: model.blocks_of(key).cloned().collect(),
        closes: model
            .closes()
            .filter(|c| within(c.target))
            .cloned()
            .collect(),
        session,
    })
}

fn differences(was: &Rows, is: &Rows) -> Vec<Change> {
    let mut out = Vec::new();
    let mut same_but_view = is.session.clone();
    same_but_view.view = was.session.view;
    if same_but_view != was.session {
        out.push(Change::Session(Box::new(is.session.clone())));
    }
    let gone = was
        .tabs
        .iter()
        .filter(|old| is.tabs.iter().all(|new| new.key != old.key));
    out.extend(gone.map(|tab| Change::TabGone(tab.key)));
    let new = is.tabs.iter().filter(|tab| !was.tabs.contains(tab));
    out.extend(new.map(|tab| Change::Tab(Box::new(tab.clone()))));
    let gone = was
        .blocks
        .iter()
        .filter(|old| is.blocks.iter().all(|new| new.key != old.key));
    out.extend(gone.map(|block| Change::BlockGone(block.key)));
    let new = is.blocks.iter().filter(|block| !was.blocks.contains(block));
    out.extend(new.map(|block| Change::Block(Box::new(block.clone()))));
    let gone = was
        .closes
        .iter()
        .filter(|old| is.closes.iter().all(|new| new.close != old.close));
    out.extend(gone.map(|close| Change::ClosingOver(close.close)));
    let new = is.closes.iter().filter(|close| !was.closes.contains(close));
    out.extend(new.map(|close| Change::Closing(Box::new(close.clone()))));
    out
}

impl Port for Host {
    type Error = Refusal;

    fn rules(&self) -> Rules {
        Rules {
            shared_dividers: true,
            one_size_owner: true,
        }
    }

    fn client(&self) -> Option<u32> {
        Some(1)
    }

    fn send(&mut self, operation: OperationId, request: &Request) -> Result<(), Refusal> {
        let owner = Caller {
            actor: Actor::owner(),
            ..Caller::server()
        };
        let result = match self.carry_out(&owner, operation, request.op().clone()) {
            Ok(reply) => {
                self.options.extend(request.options().iter().cloned());
                Ok(self.done(reply))
            }
            Err(why) => Err(NotDone::Refused(Box::new(Refused {
                reason: "refused".to_owned(),
                message: why.to_string(),
                ..Refused::default()
            }))),
        };
        self.outcomes.push(Outcome { operation, result });
        Ok(())
    }

    fn answer(&mut self, _: OperationId, _: &AskAnswer) -> Result<(), Refusal> {
        Ok(())
    }
}

impl Host {
    fn done(&self, reply: phux_core::block::Reply) -> Done {
        let made = |opened: &phux_core::block::Opened| Made {
            block: opened.block,
            alias: opened.alias,
            run: None,
        };
        let views = self
            .model
            .sessions()
            .map(|session| (session.key, session.view));
        Done {
            session: reply.session,
            tabs: reply.tabs,
            blocks: reply.blocks.iter().map(made).collect(),
            closing: reply.closing.map(|closing| Closing {
                close: closing.close,
                until: closing.until,
            }),
            views: views.collect(),
        }
    }

    /// An app's request, and its number.
    pub fn app_asks(&mut self, request: &Request) -> OperationId {
        let operation = self.operation();
        Port::send(self, operation, request).unwrap();
        operation
    }
}

/// One client of one session.
pub struct Client {
    pub session: SessionKey,
    pub mirror: Mirror,
    pub own: Own,
    /// How much of what was sent has reached it.
    pub heard: usize,
}

impl Client {
    pub fn new(host: &Host, session: SessionKey) -> Self {
        let mut client = Self {
            session,
            mirror: Mirror::new(),
            own: Own::new(),
            heard: host.sent.get(&session).map_or(0, Vec::len),
        };
        client.read(host);
        client
    }

    pub const fn view(&self) -> &phux_client_core::blocks::SessionView {
        self.mirror.view().unwrap()
    }

    pub fn read(&mut self, host: &Host) {
        if let Some(read) = host.read(self.session) {
            let _ = self.mirror.read(read);
            self.settle();
        }
    }

    pub fn settle(&mut self) {
        if let Some(view) = self.mirror.view() {
            self.own.settle(view);
        }
    }

    /// Hear everything that was sent.
    pub fn listen(&mut self, host: &Host) {
        let sent = host.sent.get(&self.session).into_iter().flatten();
        for update in sent.skip(self.heard) {
            self.heard += 1;
            let heard = self.mirror.update(update.clone());
            assert_eq!(
                heard,
                phux_client_core::blocks::Heard::Changed,
                "{update:?}"
            );
            self.settle();
        }
    }

    pub fn focus(&mut self, block: BlockKey) {
        assert!(self.own.focus(self.mirror.view().unwrap(), block));
    }

    pub fn focused(&self) -> Option<BlockKey> {
        self.own.focused(self.view())
    }

    pub fn screen(&self) -> phux_client_core::blocks::Screen {
        self.own.screen(self.view()).unwrap()
    }
}

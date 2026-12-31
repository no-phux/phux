//! A server with the registry in it, as the kit's checks want one.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use phux_core::block::{
    BlockKey, Caller, CloseTarget, Command, CreatorName, External, FlavorName, FlavorRef, HostKey,
    Model, NewBlock, OnEnd, Op, Opaque, Outcome, PlaceAt, Reach, RunId, StartNow, Why, write_row,
};
use phux_core::{Actor, InstanceId, OperationId, SequentialKeys, SessionKey, Stamp};
use phux_creator_kit::{Core, Form, Heard, Link, PATIENCE, Restart, Use};
use phux_resource::creator::{
    Answer, AnswerVerdict, CallFailed, Cut, Input, InputVerdict, Local, LogRecord, OpenView,
    Refused, Review, Size, StartFailed, Stop, Tag, ViewFailed,
};
use phux_server::creators::{Asked, ConnId, Failed, Line, Method, Opening, Registry};
use phux_server::org_store::v2::{Seed, Store};
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;
use tokio::sync::oneshot;

use crate::outputs::Rest;
use crate::store::Stored;

const HOST: HostKey = HostKey::from_bytes([0xaa; 16]);
const INTAKE: SessionKey = SessionKey::from_bytes([0; 16]);

pub type Reg = Registry<Stored, Rest>;

/// A server. Clones are the same one.
#[derive(Clone)]
pub struct Server {
    pub registry: Rc<RefCell<Option<Reg>>>,
    dir: Rc<TempDir>,
    clock: Rc<Cell<u64>>,
    servers: Rc<Cell<u8>>,
    /// Writes that still work, when they are counted.
    pub works: Rc<Cell<Option<u32>>>,
    pub commits: Rc<Cell<u64>>,
    /// Whether the registry hears of each line that is read.
    pub reads_on: Rc<Cell<bool>>,
    /// The test calls `retry` itself.
    pub by_hand: Rc<Cell<bool>>,
}

pub fn owner() -> Caller {
    Caller {
        actor: Actor::owner(),
        ..Caller::server()
    }
}

/// Where a block is in no tab.
pub const fn nowhere() -> PlaceAt {
    PlaceAt::Detached {
        session: INTAKE,
        why: Why::NotPlaced,
    }
}

impl Server {
    pub fn new() -> Self {
        Self::on(Model::new(HOST, INTAKE, Stamp(1)))
    }

    /// One where a creator has used this many ids of its own.
    pub fn with_ids(creator: &str, ids: usize) -> Self {
        let mut rows = Model::new(HOST, INTAKE, Stamp(1)).into_rows();
        rows.externals.extend((0..ids).map(|n| {
            let mut key = [0x1d; 16];
            key[..8].copy_from_slice(&n.to_be_bytes());
            External {
                creator: creator.parse().unwrap(),
                id: format!("id-{n}").parse().unwrap(),
                block: BlockKey::from_bytes(key),
                closed: None,
                last_run: None,
                last_revision: None,
                left: None,
                unshared: false,
                reach: None,
                given: false,
                extra: phux_core::block::Extra::new(),
            }
        }));
        Self::on(Model::load(rows).unwrap())
    }

    fn on(model: Model) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v2.sqlite3");
        drop(Store::create(&path, &Seed::new(model.into_rows()), Stamp(1)).unwrap());
        let server = Self {
            registry: Rc::default(),
            dir: Rc::new(dir),
            clock: Rc::new(Cell::new(1000)),
            servers: Rc::default(),
            works: Rc::default(),
            commits: Rc::default(),
            reads_on: Rc::new(Cell::new(true)),
            by_hand: Rc::default(),
        };
        server.boot(Rest::default());
        server
    }

    pub fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("v2.sqlite3")
    }

    pub fn dir(&self) -> &std::path::Path {
        self.dir.path()
    }

    /// Start a server process on what is stored.
    fn boot(&self, rest: Rest) {
        let opened = Store::open(&self.path(), self.now()).unwrap();
        assert!(!opened.mended, "{:?}", opened.unseen);
        let n = self.servers.get() + 1;
        self.servers.set(n);
        let stored = Stored {
            store: opened.store,
            seq: opened.journal_seq,
            works: self.works.clone(),
            commits: self.commits.clone(),
        };
        let keys = SequentialKeys::new([b'k', b'e', b'y', b's', 0, 0, 0, n]);
        let server = InstanceId::from_bytes([n; 16]);
        let registry = Registry::new(opened.model, stored, rest, server, Box::new(keys));
        self.registry.replace(Some(registry.unwrap()));
    }

    pub fn now(&self) -> Stamp {
        self.clock.set(self.clock.get() + 1);
        Stamp(self.clock.get())
    }

    pub fn skip_to(&self, at: Stamp) {
        self.clock.set(self.clock.get().max(at.as_millis()));
    }

    /// Wait until the registry takes more from a connection, as the server's
    /// timer would have it. Whether it is still up. A test that makes the
    /// store fail calls `retry` itself.
    pub async fn goes_on(&self, id: ConnId) -> bool {
        loop {
            let (up, wakes) = self.with(|registry, now| {
                let by_hand = self.by_hand.get() || self.works.get().is_some();
                let waits = !registry.takes_more(id) && !by_hand;
                let wakes = registry.wakes_at(now).filter(|_| waits);
                (registry.is_connected(id), wakes)
            });
            let Some(wakes) = wakes.filter(|_| up) else {
                return up;
            };
            self.skip_to(wakes);
            tokio::task::yield_now().await;
            self.with(Registry::retry);
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut Reg, Stamp) -> R) -> R {
        let now = self.now();
        f(self.registry.borrow_mut().as_mut().unwrap(), now)
    }

    pub fn see<R>(&self, f: impl FnOnce(&Reg) -> R) -> R {
        f(self.registry.borrow().as_ref().unwrap())
    }

    pub fn attach(&self, name: &CreatorName, form: Form, link: Link) -> (u8, ConnId) {
        let Link { send, mut recv } = link;
        let (peer, mut outgoing) = Line::new();
        let id = self.with(|registry, _| match form {
            Form::Outside => registry.connect(name, Box::new(peer)),
            Form::Linked => registry.connect_linked(name, Box::new(peer)),
        });
        let server = self.clone();
        let process = self.servers.get();
        tokio::task::spawn_local(async move {
            while let Some(line) = outgoing.next().await {
                if send.send(line).await.is_err() {
                    return;
                }
                if server.servers.get() == process && server.reads_on.get() {
                    server.with(|registry, now| registry.read_on(id, now));
                }
            }
        });
        let server = self.clone();
        tokio::task::spawn_local(async move {
            // It stops reading as soon as the registry gives it up.
            while let Some(line) = recv.recv().await {
                if server.servers.get() != process {
                    return;
                }
                server.with(|registry, now| registry.hear_line(id, &line, now));
                if !server.goes_on(id).await {
                    return;
                }
            }
            if server.servers.get() == process {
                server.with(|registry, _| registry.disconnected(id));
            }
        });
        (process, id)
    }

    /// A connection of this server process, by the number the kit knows.
    fn current(&self, connection: u64) -> Option<ConnId> {
        let is_now = connection >> 32 == u64::from(self.servers.get());
        is_now.then_some(ConnId(connection & 0xffff_ffff))
    }

    /// Read from a block, as the owner does.
    pub fn ask_of(
        &self,
        name: &CreatorName,
        block: BlockKey,
        used: Use,
    ) -> Local<Result<Opaque, CallFailed>> {
        Core::ask(self, name, Some(block), used, None)
    }

    pub fn ask(&self, op: Op) -> Result<phux_core::block::Applied, Failed> {
        self.ask_with(op, Vec::new(), None)
    }

    /// Ask for a new "job" of the creator with this name.
    pub fn open_job(&self, creator: &str) -> Result<BlockKey, Failed> {
        let options = Opaque {
            format: "x/1".into(),
            bytes: "".into(),
        };
        let new = new_block(&creator.parse().unwrap(), &"job".parse().unwrap(), &options);
        let op = Op::Open {
            block: Box::new(new),
            at: nowhere(),
            on: None,
        };
        let opened = self.ask_with(op, vec![options], None)?;
        Ok(opened.reply.blocks[0].block)
    }

    pub fn ask_with(
        &self,
        op: Op,
        options: Vec<Opaque>,
        saved: Option<Opaque>,
    ) -> Result<phux_core::block::Applied, Failed> {
        let mut operation = [0xee; 16];
        operation[..8].copy_from_slice(&self.now().0.to_be_bytes());
        let command = Command {
            operation: OperationId::from_bytes(operation),
            op,
        };
        let asked = Asked {
            may: &|_, _| true,
            options,
            saved,
            opening: Opening::default(),
        };
        self.with(|registry, now| registry.request(&owner(), &command, asked, now))
    }
}

pub fn new_block(creator: &CreatorName, flavor: &FlavorName, options: &Opaque) -> NewBlock {
    NewBlock {
        key: None,
        made_by: FlavorRef {
            creator: creator.clone(),
            flavor: flavor.clone(),
            from: None,
            base: None,
        },
        name: None,
        options_digest: Sha256::digest(&options.bytes).into(),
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
    }
}

/// Wait for an answer as long as the kit does.
async fn answer<T>(waiting: oneshot::Receiver<T>) -> Option<T> {
    let answer = tokio::time::timeout(PATIENCE, waiting).await;
    answer.ok()?.ok()
}

fn unknown(why: &str) -> CallFailed {
    CallFailed::Unknown { why: why.into() }
}

fn not_started(why: String) -> StartFailed {
    StartFailed {
        stage: "refused".to_owned(),
        errno: None,
        why,
    }
}

macro_rules! later {
    ($self:ident, |$server:ident| $work:expr) => {{
        let $server = $self.clone();
        Box::pin(async move { $work })
    }};
}

impl Core for Server {
    fn connect(&self, name: &CreatorName, form: Form, link: Link) -> u64 {
        let (process, id) = self.attach(name, form, link);
        (u64::from(process) << 32) | id.0
    }

    fn cut(&self, connection: u64) {
        if let Some(id) = self.current(connection) {
            self.with(|registry, _| registry.disconnected(id));
        }
    }

    fn is_connected(&self, connection: u64) -> bool {
        let id = self.current(connection);
        id.is_some_and(|id| self.see(|registry| registry.is_connected(id)))
    }

    fn restart(&self, how: Restart) -> Local<Result<(), Refused>> {
        later!(self, |server| {
            let registry = server.registry.borrow_mut().take().unwrap();
            let (_, stored, rest) = registry.into_parts();
            drop(stored);
            let kept = match how {
                Restart::Upgrade => rest,
                Restart::Cold => Rest {
                    ended: rest.ended,
                    given: rest.given,
                    ..Rest::default()
                },
            };
            server.boot(kept);
            Ok(())
        })
    }

    fn model(&self) -> Model {
        self.see(|registry| registry.model().clone())
    }

    fn written(&self) -> String {
        let mut all = String::new();
        let rows = Core::model(self).into_rows();
        for receipt in &rows.receipts {
            all += &write_row(receipt).unwrap();
        }
        for block in &rows.blocks {
            all += &write_row(block).unwrap();
        }
        for external in &rows.externals {
            all += &write_row(external).unwrap();
        }
        // And whatever the files hold.
        for entry in std::fs::read_dir(self.dir()).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap_or_default();
            all += &String::from_utf8_lossy(&bytes);
        }
        self.see(|registry| all + &format!("{:?}", registry.around()))
    }

    fn ended(&self, block: BlockKey, run: RunId) -> Option<Outcome> {
        self.see(|registry| registry.around().ended.get(&(block, run)).cloned())
    }

    fn heard(&self, block: BlockKey) -> Heard {
        let kept = self.with(|registry, _| {
            let payload = registry.keep_mut().store.payload(block).unwrap();
            payload.and_then(|payload| payload.saved)
        });
        self.see(|registry| {
            let snapshots = registry.around().snapshots.iter();
            let own = snapshots.filter(|((key, _), _)| *key == block);
            Heard {
                status: registry.status(block),
                asks: registry.asks(block),
                snapshots: own
                    .map(|((_, name), value)| (name.clone(), value.clone()))
                    .collect(),
                kept,
            }
        })
    }

    fn log(&self, block: BlockKey, output: &Tag) -> Vec<LogRecord> {
        self.see(|registry| {
            let logs = registry.around().logs.iter();
            let mut own = logs.filter(|((key, _, name), _)| *key == block && name == output);
            own.next_back()
                .map_or_else(Vec::new, |(_, log)| log.records.clone())
        })
    }

    fn stream(&self, block: BlockKey, output: &Tag) -> (u64, Vec<u8>) {
        let key = (block, output.clone());
        self.see(|registry| registry.around().streams.get(&key).cloned())
            .unwrap_or_default()
    }

    fn open(
        &self,
        creator: &CreatorName,
        flavor: &FlavorName,
        options: Opaque,
        saved: Option<Opaque>,
    ) -> Local<Result<(BlockKey, RunId), StartFailed>> {
        let new = new_block(creator, flavor, &options);
        later!(self, |server| {
            let op = Op::Open {
                block: Box::new(new),
                at: nowhere(),
                on: None,
            };
            let opened = server.ask_with(op, vec![options], saved);
            let opened = opened.map_err(|failed| not_started(failed.to_string()))?;
            let block = opened.reply.blocks[0].block;
            let run = phux_core::block::RunId::FIRST;
            let started = server.with(|registry, _| registry.when_started(block, run));
            match answer(started).await {
                Some(Ok(())) => Ok((block, run)),
                Some(Err(failed)) => Err(failed),
                None => Err(not_started("the creator never said".to_owned())),
            }
        })
    }

    fn review(
        &self,
        creator: &CreatorName,
        flavor: &FlavorName,
        saved: Opaque,
    ) -> Local<Result<Review, Refused>> {
        let waiting = self.with(|registry, _| registry.review(creator, flavor, saved, None));
        Box::pin(async move {
            let review = answer(waiting?).await;
            review.unwrap_or_else(|| Err(Refused::new("nobody can say")))
        })
    }

    fn ask(
        &self,
        creator: &CreatorName,
        of: Option<BlockKey>,
        used: Use,
        operation: Option<OperationId>,
    ) -> Local<Result<Opaque, CallFailed>> {
        let method = Method {
            name: used.method,
            args: used.args,
            names: None,
            from: used.from,
            operation,
        };
        let waiting = self.with(|registry, _| match of {
            Some(block) => registry.call(block, method),
            None => registry.call_creator(creator, method),
        });
        Box::pin(async move {
            let result = answer(waiting?).await;
            result.unwrap_or_else(|| Err(unknown("the creator never said")))
        })
    }

    fn answer(&self, block: BlockKey, given: Answer) -> Local<AnswerVerdict> {
        let as_person = if given.by == owner().attribution() {
            Ok(())
        } else {
            Err("not the owner".to_owned())
        };
        let waiting = self.with(|registry, now| registry.answer(block, given, as_person, now));
        Box::pin(async move {
            match waiting {
                Ok(waiting) => answer(waiting).await.unwrap_or(AnswerVerdict::Unknown),
                Err(verdict) => verdict,
            }
        })
    }

    fn input(&self, block: BlockKey, input: Input) -> Local<Option<InputVerdict>> {
        let waiting = self.with(|registry, _| registry.input(block, input));
        Box::pin(async move { answer(waiting.ok()??).await })
    }

    fn view(&self, block: BlockKey, view: OpenView) -> Local<Result<Cut, ViewFailed>> {
        let waiting = self.with(|registry, _| registry.view(block, view));
        Box::pin(async move {
            let refused = |refused: Refused| ViewFailed::Refused { why: refused.why };
            let cut = answer(waiting.map_err(refused)?).await;
            cut.unwrap_or_else(|| Err(refused(Refused::new("it never said"))))
        })
    }

    fn save(&self, block: BlockKey) -> Local<Result<Option<Opaque>, Refused>> {
        let waiting = self.with(|registry, _| registry.save(block));
        Box::pin(async move {
            let saved = answer(waiting?).await;
            saved.unwrap_or_else(|| Err(Refused::new("it never said")))
        })
    }

    fn resize(&self, block: BlockKey, size: Size) {
        drop(self.with(|registry, _| registry.resize(block, size)));
    }

    fn stop(&self, block: BlockKey, how: Stop) {
        let run = Core::model(self).block(block).and_then(|b| b.run.clone());
        if let Some(run) = run {
            let op = Op::StopRun {
                block,
                run: run.id,
                force: how == Stop::Now,
            };
            drop(Self::ask(self, op));
        }
    }

    fn close(&self, block: BlockKey) -> Result<(), Refused> {
        let op = Op::Close {
            target: CloseTarget::Block(block),
            undo_for_ms: 0,
            only_if_empty: false,
            force: false,
        };
        let closed = Self::ask(self, op);
        closed
            .map(|_| ())
            .map_err(|failed| Refused::new(failed.to_string()))
    }

    fn place(&self, block: BlockKey) -> Result<(), Refused> {
        let session = Core::model(self).block(block).map_or(INTAKE, |b| b.session);
        let at = PlaceAt::NewTab {
            session,
            index: None,
            name: None,
        };
        let placed = Self::ask(self, Op::Place { block, at });
        placed
            .map(|_| ())
            .map_err(|failed| Refused::new(failed.to_string()))
    }
}

/// Run on one thread with a clock that jumps, and never forever.
pub fn run(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    let local = tokio::task::LocalSet::new();
    let done = runtime.block_on(
        local.run_until(async { tokio::time::timeout(Duration::from_secs(600), test).await }),
    );
    done.expect("the test waited ten minutes of its own time for something");
}

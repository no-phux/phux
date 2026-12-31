//! A computer without a network, for the tests: the real model of sessions,
//! tabs and blocks, and what its server would say.

use std::collections::BTreeMap;
use std::sync::Arc;

use phux_client::blocks::{Became, Computer, StandIn, State, Welcome, same};
use phux_client_core::blocks::{
    Activity, AnswerBy, Ask, AskForm, AskOption, BlockRead, HostLine, HostRead, Link, Live, Read,
    SessionLine, Status,
};
use phux_core::block::{
    BlockKey, Caller, CloseTarget, Command, CreatorGeneration, EndsWith, Facts, Filled, FlavorRef,
    Given, HostKey, Model, NewBlock, Notices, OnEnd, Op, Open, PlaceAt, Reach, Registered, Side,
    StartNow, Why, apply,
};
use phux_core::{
    Actor, Attrs, InstanceId, OperationId, SequentialKeys, SessionKey, SessionLifetime, Stamp,
};
use phux_protocol::approvals::Approval;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::host::{ApprovalsAnswer, JSON, REPLY, reply_bytes};
use phux_protocol::v2::server::{
    BlockResult, CutBegin, CutChunk, CutReady, Failed, Failure, Output, ViewOpened,
};
use phux_protocol::wire::frame::{
    CommandResult, CommandValue, ErrorCode, FileUploadAck, FrameKind,
};

use super::Server;

mod paper;

pub(crate) const HOST: HostKey = HostKey::from_bytes([0xaa; 16]);
const SHELL: &str = "phux.terminal";
/// One that this app knows nothing of.
const BOARD: &str = "acme.board";
const AGENT: &str = "phux.claude";
const LOG: &str = wire::agent::CREATOR;

/// The computer, and what is true of it.
pub(crate) struct Scene {
    stand_in: StandIn,
    model: Model,
    live: BTreeMap<BlockKey, Live>,
    keys: SequentialKeys,
    clock: u64,
    streams: u64,
    /// The size of the last view.
    size: Option<wire::Size>,
    pub(crate) work: SessionKey,
    pub(crate) shell: BlockKey,
    pub(crate) agent: BlockKey,
    pub(crate) board: BlockKey,
    /// Whether the person looked at a session here before.
    pub(crate) visited: bool,
}

/// What a client asked for.
pub(crate) type Asked = (
    Vec<(wire::OperationId, phux_client::blocks::Once)>,
    Vec<FromClient>,
);

impl Scene {
    /// Two sessions: a shell beside an agent, a board nobody here can draw in
    /// a tab of its own, and an empty session.
    pub(crate) fn new() -> (Server, Self) {
        let (computer, stand_in) = Computer::stand_in(Arc::new(|| {}));
        let none = SessionKey::from_bytes([0; 16]);
        let nothing = BlockKey::from_bytes([0; 16]);
        let mut scene = Self {
            stand_in,
            model: Model::new(HOST, none, Stamp(1)),
            live: BTreeMap::new(),
            keys: SequentialKeys::new(*b"phonekey"),
            clock: 1000,
            streams: 0,
            size: None,
            work: none,
            shell: nothing,
            agent: nothing,
            board: nothing,
            visited: true,
        };
        scene.session("notes");
        scene.work = scene.session("release");
        let new_tab = |session| PlaceAt::NewTab {
            session,
            index: None,
            name: None,
        };
        scene.shell = scene.open(SHELL, "build", new_tab(scene.work));
        let beside = PlaceAt::Beside {
            block: scene.shell,
            side: Side::Right,
            share: None,
        };
        scene.agent = scene.open(AGENT, "Release review", beside);
        scene.board = scene.open(BOARD, "Sprint 12", new_tab(scene.work));
        scene.runs(scene.shell);
        (Server::new(computer, "studio".to_owned()), scene)
    }

    fn session(&mut self, name: &str) -> SessionKey {
        let made = self.apply(Op::SessionCreate {
            name: name.to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Attrs::default(),
            tabs: Vec::new(),
        });
        made.session.unwrap()
    }

    /// A session with a shell is made. This phone reads of it when
    /// [`Self::tell`] is called.
    pub(crate) fn makes(&mut self, name: &str) -> (SessionKey, BlockKey) {
        let session = self.session(name);
        let at = PlaceAt::NewTab {
            session,
            index: None,
            name: None,
        };
        (session, self.open(SHELL, "zsh", at))
    }

    fn open(&mut self, creator: &str, name: &str, at: PlaceAt) -> BlockKey {
        self.open_bound(creator, name, at, None)
    }

    /// The agent in a block has a session, whose key this is.
    pub(crate) fn talks(&mut self, block: BlockKey) -> BlockKey {
        let at = PlaceAt::Detached {
            session: self.work,
            why: Why::NoView,
        };
        let session = self.open_bound(LOG, "log", at, Some(block));
        self.tell();
        session
    }

    fn open_bound(
        &mut self,
        creator: &str,
        name: &str,
        at: PlaceAt,
        bound_to: Option<BlockKey>,
    ) -> BlockKey {
        let is_shell = creator == SHELL;
        let block = NewBlock {
            key: None,
            made_by: FlavorRef {
                creator: creator.parse().unwrap(),
                flavor: "plain".parse().unwrap(),
                from: None,
                base: None,
            },
            name: Some(name.to_owned()),
            options_digest: [7; 32],
            on_end: OnEnd::Remove,
            bound_to,
            runs_in: None,
            acts_for: None,
            parent: None,
            reach: Reach::Granted,
            external: (!is_shell).then(|| "it".parse().unwrap()),
            borrow: false,
            start: if is_shell {
                StartNow::Yes
            } else {
                StartNow::AlreadyRunning
            },
            notices: None,
        };
        let block = Box::new(block);
        let made = self.apply(Op::Open {
            block,
            at,
            on: None,
        });
        made.blocks[0].block
    }

    /// Its program is up.
    fn runs(&mut self, block: BlockKey) {
        self.apply(Op::RunStarted {
            block,
            run: self.model.block(block).unwrap().run.as_ref().unwrap().id,
            generation: CreatorGeneration(3),
            proc: None,
        });
    }

    /// It is closed, for good.
    pub(crate) fn closes(&mut self, block: BlockKey) {
        self.apply(Op::Close {
            target: CloseTarget::Block(block),
            undo_for_ms: 0,
            only_if_empty: false,
            force: true,
        });
        self.tell();
    }

    pub(crate) fn notices(&mut self, block: BlockKey, notices: Notices) {
        self.apply(Op::BlockNotices { block, notices });
        self.tell();
    }

    fn apply(&mut self, op: Op) -> phux_core::block::Reply {
        self.clock += 1;
        let generation = CreatorGeneration(3);
        let creator = match &op {
            Op::Open { block, .. } => Some(block.made_by.creator.clone()),
            _ => None,
        };
        let is_shell = creator.as_ref().is_some_and(|name| name.as_str() == SHELL);
        let person = Caller {
            actor: Actor::owner(),
            creator: creator
                .clone()
                .filter(|_| !is_shell)
                .map(|name| Registered { name, generation }),
            ..Caller::server()
        };
        // Only the server says that something runs.
        let caller = match op {
            Op::RunStarted { .. } => Caller::server(),
            _ => person,
        };
        let facts = Facts {
            placeable: true,
            needs_binding: false,
            can_be_bound_to: true,
            can_run_again: is_shell,
            controllable: is_shell,
            ends_with: if is_shell {
                EndsWith::Server
            } else {
                EndsWith::Itself
            },
            holds_server: true,
            converses: creator.as_ref().is_some_and(|name| name.as_str() == AGENT),
        };
        let started_by = caller.attribution();
        let filled: Vec<_> = creator
            .iter()
            .map(|_| Filled {
                facts,
                started_by: started_by.clone(),
            })
            .collect();
        let creators = [SHELL, AGENT, BOARD, LOG];
        let creators = creators.map(|name| (name.parse().unwrap(), [generation].into()));
        let given = Given {
            server: InstanceId::from_bytes([1; 16]),
            creators: &creators.into(),
            filled: &filled,
            may: &|_, _| true,
        };
        let operation = OperationId::from_bytes(u128::from(self.clock).to_be_bytes());
        let command = Command { operation, op };
        let now = Stamp(self.clock);
        let keys = &mut self.keys;
        let applied = apply(&self.model, &command, &given, &caller, now, keys).unwrap();
        self.model.commit(&applied.transition);
        applied.reply
    }

    /// Something about a block is another now.
    pub(crate) fn now(&mut self, block: BlockKey, change: impl FnOnce(&mut Live)) {
        change(self.live.entry(block).or_default());
        self.clock += 1;
        self.tell();
    }

    pub(crate) fn hears(&self, event: wire::server::EventSent) {
        self.stand_in.says(event);
    }

    /// The computer answers, with everything it has.
    pub(crate) fn comes(&self) {
        self.stand_in.comes(Welcome {
            host: wire::HostKey::from_bytes(*HOST.as_bytes()),
            client: 7,
            you: Some(paper::owner().into()),
            protocol: phux_protocol::v2::VERSION,
            version: "2.0.0".to_owned(),
            old_too: false,
        });
        self.tell();
    }

    pub(crate) fn goes(&self, state: State) {
        self.stand_in.goes(state);
    }

    /// What came of something that was asked for.
    pub(crate) fn became(&self, operation: wire::OperationId, how: Became) {
        self.stand_in.became(operation, how);
    }

    fn lines(&self) -> Vec<SessionLine> {
        let lines = self.model.sessions().map(|session| {
            let blocks = self.blocks(session.key);
            SessionLine {
                host: HOST,
                session: session.clone(),
                blocks: blocks.len().try_into().unwrap(),
                needs_you: count(&blocks, |read| !read.live.asks.is_empty()),
                unseen: count(&blocks, |read| read.live.finished_unseen()),
                shown_at: (self.visited && session.key == self.work).then_some(Stamp(9)),
            }
        });
        lines.collect()
    }

    pub(crate) fn tell(&self) {
        self.stand_in.host(HostRead {
            host: HOST,
            server: InstanceId::from_bytes([1; 16]),
            name: "studio".to_owned(),
            intake: self.model.intake(),
            live: self.clock,
            sessions: self.lines(),
            hosts: vec![HostLine {
                host: HostKey::from_bytes([0xbb; 16]),
                name: "mini".to_owned(),
                link: Open::Known(Link::Up),
                note: None,
            }],
            clients: Vec::new(),
        });
        for session in self.model.sessions() {
            let tabs = session.tabs.iter().map(|tab| self.model.tab(*tab).unwrap());
            self.stand_in.session(Read {
                host: HOST,
                server: InstanceId::from_bytes([1; 16]),
                view: session.view,
                live: self.clock,
                session: session.clone(),
                tabs: tabs.cloned().collect(),
                blocks: self.blocks(session.key),
                closes: Vec::new(),
                left: Vec::new(),
            });
        }
    }

    fn blocks(&self, session: SessionKey) -> Vec<BlockRead> {
        let blocks = self.model.blocks().filter(|block| block.session == session);
        let read = |block: &phux_core::block::Block| BlockRead {
            live: self.live.get(&block.key).cloned().unwrap_or_default(),
            block: block.clone(),
        };
        blocks.map(read).collect()
    }

    pub(crate) fn asked(&self) -> Asked {
        self.stand_in.asked()
    }

    /// Answer the views that were asked for since, each with `screen` as what
    /// its program wrote. What else was asked.
    pub(crate) fn shows(&mut self, screen: &str, size: Option<(u32, u32)>) -> Asked {
        self.opens(screen, size, None)
    }

    /// The same, but the server has older lines than those.
    pub(crate) fn shows_newest(&mut self, screen: &str) -> Asked {
        self.opens(screen, None, Some(true))
    }

    /// What the last view shows is drawn anew, with every line there is.
    pub(crate) fn draws_again(&self, screen: &str) {
        self.draws(stream(self.streams), self.size.clone(), screen, None);
    }

    /// The program of the last view writes.
    pub(crate) fn writes(&self, text: &str) {
        self.stand_in.says(Output {
            stream: stream(self.streams),
            cut: 1,
            seq: 1,
            bytes: wire::Data(text.as_bytes().to_vec().into()),
        });
    }

    fn opens(&mut self, screen: &str, size: Option<(u32, u32)>, leaves_out: Option<bool>) -> Asked {
        let (once, said) = self.asked();
        let mut rest = Vec::new();
        for message in said {
            let FromClient::ViewOpen(open) = message else {
                rest.push(message);
                continue;
            };
            let mut at = open.size.unwrap_or(wire::Size {
                width: 80,
                height: 24,
                unit: wire::Open::Known(wire::SizeUnit::Cells),
                cell: None,
            });
            if let Some((width, height)) = size {
                (at.width, at.height) = (width, height);
            }
            self.streams += 1;
            let stream = stream(self.streams);
            self.stand_in.says(ViewOpened {
                request_id: open.request_id,
                stream,
                delivery: wire::DeliveryKind::Stream,
                format: wire::terminal::VT.to_owned(),
                run: wire::RunId(1),
                input: vec![
                    wire::terminal::EVENT.to_owned(),
                    wire::terminal::EVENTS.to_owned(),
                ],
                log: None,
            });
            self.draws(stream, Some(at.clone()), screen, leaves_out);
            self.size = Some(at);
        }
        (once, rest)
    }

    fn draws(
        &self,
        stream: phux_protocol::ids::StreamId,
        size: Option<wire::Size>,
        screen: &str,
        leaves_out: Option<bool>,
    ) {
        self.stand_in.says(CutBegin {
            stream,
            cut: 1,
            after: 0,
            size,
            format: wire::terminal::VT.into(),
            leaves_out,
        });
        self.stand_in.says(CutChunk {
            stream,
            cut: 1,
            index: 0,
            bytes: wire::Data(screen.as_bytes().to_vec().into()),
        });
        self.stand_in.says(CutReady { stream, cut: 1 });
    }

    /// The answer to a piece of a file: the next byte, and where all of it is.
    pub(crate) fn landed(&self, request_id: u32, next_offset: u64, path: Option<&str>) {
        let path = path.map(str::to_owned);
        let ack = CommandValue::FileUpload(FileUploadAck { next_offset, path });
        let answer = FrameKind::CommandResult {
            request_id: 0,
            result: CommandResult::OkWith(ack),
        };
        self.stand_in.says(BlockResult {
            request_id,
            operation: None,
            result: wire::Opaque::new(REPLY, reply_bytes(&answer)),
        });
    }

    /// What waits for the owner's yes, as the answer to the request.
    pub(crate) fn holds(&self, request_id: u32, seen: u64, approvals: Vec<Approval>) {
        self.answers(request_id, &ApprovalsAnswer { seen, approvals });
    }

    pub(crate) fn answers(&self, request_id: u32, answer: &impl serde::Serialize) {
        self.stand_in.says(BlockResult {
            request_id,
            operation: None,
            result: wire::Opaque::new(JSON, serde_json::to_vec(answer).unwrap()),
        });
    }

    /// What it has linked: one that has what this one has, and one away.
    pub(crate) fn has_linked(&self, request_id: u32) {
        let line = |line: SessionLine| {
            wire::Kept::from(wire::SessionLine {
                host: same(&line.host).unwrap(),
                session: same(&line.session).unwrap(),
                blocks: line.blocks,
                needs_you: line.needs_you,
                unseen: line.unseen,
                shown_at: None,
            })
        };
        let view = wire::HostView {
            host: wire::HostKey::from_bytes([0xbb; 16]),
            server: wire::InstanceId::from_bytes([2; 16]),
            name: "mini".to_owned(),
            intake: same(&self.model.intake()).unwrap(),
            opens: None,
            live: 1,
            sessions: self.lines().into_iter().map(line).collect(),
            hosts: Vec::new(),
            clients: Vec::new(),
            owed: Vec::new(),
            stops: Vec::new(),
            extra: wire::Extra::new(),
        };
        let mini = wire::host::Computer {
            name: "mini".to_owned(),
            view: Some(view),
            why: None,
        };
        let away = wire::host::Computer {
            name: "rack".to_owned(),
            view: None,
            why: Some("it did not answer within 3 s".to_owned()),
        };
        self.answers(request_id, &[mini, away]);
    }

    pub(crate) fn refuses(&self, request_id: u32, message: &str) {
        self.fails(request_id, ErrorCode::PermissionDenied, message);
    }

    pub(crate) fn fails(&self, request_id: u32, code: ErrorCode, message: &str) {
        self.stand_in.says(Failed {
            request_id: Some(request_id),
            code,
            message: message.to_owned(),
            refusal: None,
            outcome: Some(Failure::Refused),
            operation: None,
        });
    }

    /// The agent waits for an answer.
    pub(crate) fn asks(&mut self, form: AskForm) {
        let ask = Ask {
            id: "publish".to_owned(),
            revision: 1,
            title: "The arm64 build is ready. Should I run the native checks before \
                    publishing the phone update?"
                .to_owned(),
            body: None,
            form: form.into(),
            open_in: None,
            answerable: true,
            answer_by: Open::Known(AnswerBy::Person),
            until: None,
            exact: true,
        };
        self.now(self.agent, |live| live.asks = vec![ask]);
    }

    /// A block says how it is doing.
    pub(crate) fn says(&mut self, block: BlockKey, activity: Activity, note: &str) {
        self.now(block, |live| {
            live.status = Some(Status {
                title: None,
                activity: activity.into(),
                directory: None,
                progress: None,
                note: Some(note.to_owned()),
                detail: None,
            });
        });
    }
}

/// As the server does it: one that is muted isn't in them.
fn count(blocks: &[BlockRead], is: impl Fn(&BlockRead) -> bool) -> u32 {
    let counted = blocks.iter().filter(|read| read.block.is_counted());
    let count = counted.filter(|read| is(read)).count();
    count.try_into().unwrap()
}

/// Three answers to choose from.
pub(crate) fn choice(many: bool) -> AskForm {
    let labels = [
        ("run", "Run the native checks"),
        ("review", "Let me review the changes before publishing"),
        ("wait", "Wait"),
    ];
    let options = labels.map(|(id, label)| AskOption {
        id: id.to_owned(),
        label: label.to_owned(),
        note: None,
    });
    AskForm::Choice {
        options: options.into(),
        many,
        custom: false,
    }
}

fn stream(number: u64) -> phux_protocol::ids::StreamId {
    phux_protocol::ids::StreamId::new(number).unwrap()
}

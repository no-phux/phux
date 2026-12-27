//! Who comes in with a grant, what they ask, and what they hear.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use bytes::BytesMut;
use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{BlockRef, Evidence, FlavorRef};
use phux_core::{FreshKeys as _, SessionLifetime};
use phux_creator_kit::toy::Echo;
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{self as ask, FromClient, Hold};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::wire::framing::split_frame;
use phux_resource::creator::{
    BlockPort, Call, CallFailed, Creator, CreatorPort, Declaration, Effect, Local, MethodSpec,
    Need, Refused, Repeat, Resume, Review, Start, StartFailed, Started,
};
use tokio::task::JoinHandle;

use super::super::super::client::{Out, Written};
use super::super::super::fixture::a_host;
use super::super::super::host::{Host, owner};
use super::super::super::listeners::Who;
use crate::creators::{ConnId, Linked as Connected, Said};

use super::super::*;
use crate::audit::AuditActor;
use crate::policy::testing::{parse_scopes, scoped_grant};
use crate::state::OsKeys;

pub(in crate::server2) type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// One line of text that shows what is typed into it, and the same as a whole
/// screen of the machine would be: it takes the class for that. The verbs are
/// what opening one takes.
#[derive(Debug)]
struct Line(Echo, &'static str, Option<ControlClass>, &'static [Verb]);

impl Creator for Line {
    fn declare(&self) -> Declaration {
        let mut said = self.0.declare();
        said.name = self.1.parse().unwrap_or(said.name);
        for flavor in &mut said.flavors {
            flavor.open_need = Need::of(self.3);
            flavor.open_need.class = self.2;
            flavor.input_need.class = self.2;
            flavor.methods.push(MethodSpec {
                name: super::super::super::terminal::named(CLEAR),
                effect: Effect::Write,
                need: Need::of(&[Verb::Signal]),
                drives: false,
                args_schema: None,
                result_schema: None,
                repeat: Repeat::Once,
                timeout_ms: 1_000,
            });
            for output in &mut flavor.outputs {
                output.watch.class = self.2;
            }
        }
        said
    }

    fn registered(&self, core: CreatorPort) {
        self.0.registered(core);
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        self.0.start(start, core)
    }

    fn review(
        &self,
        flavor: &phux_core::block::FlavorName,
        saved: &phux_core::block::Opaque,
        kept: Option<&phux_core::block::Opaque>,
    ) -> Result<Review, Refused> {
        let mut review = self.0.review(flavor, saved, kept)?;
        review.needs_owner = saved.bytes.starts_with(b"ask");
        // It calls itself what it says.
        review.summary.argv = vec![String::from_utf8_lossy(&saved.bytes).into_owned()];
        Ok(review)
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        self.0.resume(resume, core)
    }

    fn call(&self, call: Call) -> Local<Result<phux_core::block::Opaque, CallFailed>> {
        self.0.call(call)
    }
}

/// A method that would change something. No block has it, and says so.
pub(in crate::server2) const CLEAR: &str = "clear";
pub(in crate::server2) const LINE: &str = "toy.echo";
pub(in crate::server2) const DISPLAY: &str = "toy.display";

pub(in crate::server2) struct Place {
    pub(in crate::server2) host: Host,
    /// The session guests are let into, and another one.
    pub(in crate::server2) ours: SessionKey,
    pub(in crate::server2) theirs: SessionKey,
    /// What each creator says comes in through its own.
    pub(in crate::server2) pumps: Vec<JoinHandle<()>>,
    /// What [`LINE`] says.
    line: Option<(ConnId, Said)>,
    _dir: tempfile::TempDir,
}

/// One at the other end of a connection.
pub(in crate::server2) struct Guest {
    pub(in crate::server2) host: Host,
    pub(in crate::server2) id: u32,
    written: Written,
    /// Bytes of it that were not read yet.
    bytes: BytesMut,
    /// What came and was not looked at yet.
    came: VecDeque<ToClient>,
    asked: u32,
}

pub(in crate::server2) fn same<T: serde::de::DeserializeOwned>(
    of: &impl serde::Serialize,
) -> Tested<T> {
    Ok(serde_json::from_value(serde_json::to_value(of)?)?)
}

pub(in crate::server2) fn opening(creator: &str) -> Tested<Opening> {
    let made_by = FlavorRef {
        creator: creator.parse()?,
        flavor: Echo::flavor(),
        base: None,
        from: None,
    };
    Ok(Opening::new(made_by, Echo::options("hello ")))
}

/// Longer than anything here takes on a busy machine.
const SOON: Duration = Duration::from_secs(30);

/// Whether it is what a request gets, and not what comes unasked.
pub(in crate::server2) const fn is_answer(one: &ToClient) -> bool {
    !matches!(
        one,
        ToClient::HelloOk(_)
            | ToClient::EventSent(_)
            | ToClient::Output(_)
            | ToClient::CutBegin(_)
            | ToClient::CutChunk(_)
            | ToClient::CutReady(_)
            | ToClient::ViewEnd(_)
            | ToClient::ViewRefused(_)
    )
}

impl Place {
    pub(in crate::server2) async fn new() -> Tested<Self> {
        let (dir, host) = a_host()?;
        let nothing = SessionKey::from_bytes([0; 16]);
        let mut place = Self {
            host,
            ours: nothing,
            theirs: nothing,
            pumps: Vec::new(),
            line: None,
            _dir: dir,
        };
        for (name, class) in [(LINE, None), (DISPLAY, Some(ControlClass::Display))] {
            let line = Line(Echo::default(), name, class, &[Verb::Create]);
            let (id, said, pump) = place.link(name, Arc::new(line)).await?;
            place.pumps.push(pump);
            place.line.get_or_insert((id, said));
        }
        let mut owner = place.join(&ConnectionGrant::owner());
        for (name, at) in [("ours", 0), ("theirs", 1)] {
            let life = SessionLifetime::Persistent;
            let made =
                Request::create_session(name.into(), life, same(&serde_json::json!({}))?, &[]);
            let made = owner.apply(&made).await?.map_err(|no| no.message)?;
            let key = same(&made.session)?;
            *[&mut place.ours, &mut place.theirs][at] = key;
        }
        Ok(place)
    }

    /// Take a creator in, which is called that.
    pub(super) async fn hold(
        &self,
        name: &str,
        creator: Arc<dyn Creator>,
    ) -> Tested<JoinHandle<()>> {
        Ok(self.link(name, creator).await?.2)
    }

    /// Nothing that [`LINE`] says is heard any more, until this is called.
    pub(in crate::server2) fn holds_back(&self) -> Tested<impl FnOnce() + use<>> {
        let (id, said) = self.line.clone().ok_or("no line")?;
        self.pumps.first().ok_or("no pump")?.abort();
        let host = self.host.clone();
        Ok(move || drop(tokio::task::spawn_local(host.pump(id, said))))
    }

    /// One more line that is called that. The owner can be asked whether
    /// somebody may open one: they are not asked for `create` alone.
    pub(in crate::server2) async fn link_line(&self, name: &'static str) -> Tested<ConnId> {
        let line = Line(Echo::default(), name, None, &[Verb::Create, Verb::Signal]);
        Ok(self.link(name, Arc::new(line)).await?.0)
    }

    async fn link(
        &self,
        name: &str,
        creator: Arc<dyn Creator>,
    ) -> Tested<(ConnId, Said, JoinHandle<()>)> {
        let name = name.parse()?;
        let (linked, said) = Connected::new(creator, BTreeMap::new(), None);
        let id = self.host.with(|server, _| {
            let registry = &mut server.registry;
            registry.connect_built_in(&name, linked, said.clone())
        });
        let pump = tokio::task::spawn_local(self.host.clone().pump(id, said.clone()));
        let is_here = |server: &Server| server.registry.declared_by(&name).is_some();
        while !self.host.with(|server, _| is_here(server)) {
            tokio::task::yield_now().await;
        }
        Ok((id, said, pump))
    }

    pub(in crate::server2) fn join(&self, grant: &ConnectionGrant) -> Guest {
        self.join_as(grant, false)
    }

    pub(in crate::server2) fn join_as(&self, grant: &ConnectionGrant, only_looks: bool) -> Guest {
        let mut hello = ask::Hello::new("a guest");
        hello.only_looks = Some(only_looks);
        hello.features = Some(vec![wire::OPEN_LINK.to_owned()]);
        self.joins(grant, &hello)
    }

    /// One whom a linked computer passes on, with what they may there.
    pub(in crate::server2) fn passed_on(&self, may: &[&str]) -> Guest {
        let mut hello = ask::Hello::new("a guest");
        hello.within = Some(may.iter().map(|&word| word.to_owned()).collect());
        self.joins(&ConnectionGrant::owner(), &hello)
    }

    fn joins(&self, grant: &ConnectionGrant, hello: &ask::Hello) -> Guest {
        let mut caller = owner();
        caller.actor.principal = grant.principal().clone();
        let who = Who {
            grant: grant.clone(),
            bearer: None,
            caller,
            has_left: false,
            actor: AuditActor::server(),
            link: None,
        };
        self.joins_as(who, hello)
    }

    /// Somebody whom the policy has let in.
    pub(in crate::server2) fn joins_as(&self, who: Who, hello: &ask::Hello) -> Guest {
        let (out, written) = Out::new();
        let id = self.host.with(|server, _| server.join(hello, who, out));
        let host = self.host.clone();
        Guest {
            host,
            id,
            written,
            bytes: BytesMut::new(),
            came: VecDeque::new(),
            asked: 0,
        }
    }

    pub(in crate::server2) fn guest(&self, scopes: &[&str]) -> Tested<Guest> {
        Ok(self.join(&scoped_grant(&parse_scopes(scopes), None)?))
    }

    /// A block that the owner opens, once it runs.
    pub(in crate::server2) async fn block(
        &self,
        creator: &str,
        session: SessionKey,
    ) -> Tested<BlockKey> {
        self.open(opening(creator)?, session).await
    }

    pub(in crate::server2) async fn open(
        &self,
        opening: Opening,
        session: SessionKey,
    ) -> Tested<BlockKey> {
        let mut owner = self.join(&ConnectionGrant::owner());
        let opens = Request::open_tab(session, None, &OpenTab::of(opening));
        let made = owner.apply(&opens).await?.map_err(|no| no.message)?;
        let block = same(&made.blocks.first().ok_or("no block")?.block.block)?;
        let started = self.host.with(|server, _| {
            let run = server.known.block(block)?.run.as_ref()?.id;
            Some(server.registry.when_started(block, run))
        });
        let started = started.ok_or("it was not started")?.await?;
        started.map_err(|why| format!("{why:?}"))?;
        Ok(block)
    }
}

impl Guest {
    pub(in crate::server2) fn leave(self) {
        self.host.with(|server, _| server.leave(self.id));
    }

    pub(in crate::server2) fn tell(&self, message: impl Into<FromClient>) {
        let message = message.into();
        self.host
            .with(|server, now| server.hear(self.id, message, now));
    }

    /// From now on it is a program in that block.
    pub(in crate::server2) fn sits_in(&self, block: BlockKey) {
        self.host.with(|server, _| {
            let host = server.known.host();
            if let Some(one) = server.clients.get_mut(&self.id) {
                one.caller.block = Some(BlockRef { host, block });
            }
        });
    }

    /// The server can't tell which program it is.
    pub(in crate::server2) fn is_unplaced(&self) {
        self.host.with(|server, _| {
            if let Some(one) = server.clients.get_mut(&self.id) {
                one.caller.evidence = Evidence::Unconfirmed;
            }
        });
    }

    /// Read what was written to it.
    fn sort(&mut self) -> Tested {
        while let Some(frame) = split_frame(&mut self.bytes)? {
            if let wire::FromServer::Client(message) = wire::FromServer::decode(&frame.freeze())? {
                self.came.push_back(message);
            }
        }
        Ok(())
    }

    /// Everything that is here now.
    pub(in crate::server2) fn heard(&mut self) -> Tested<Vec<ToClient>> {
        while self.written.pull(&mut self.bytes) {}
        self.sort()?;
        Ok(self.came.drain(..).collect())
    }

    /// Wait for one like that, which is the last of what is given.
    pub(in crate::server2) async fn until(
        &mut self,
        is_it: impl Fn(&ToClient) -> bool,
    ) -> Tested<Vec<ToClient>> {
        let comes = async {
            loop {
                if let Some(at) = self.came.iter().position(&is_it) {
                    return Ok(self.came.drain(..=at).collect());
                }
                if !self.written.fill(&mut self.bytes).await {
                    return Err("it was let go".into());
                }
                self.sort()?;
            }
        };
        tokio::time::timeout(SOON, comes).await?
    }

    /// The answer to one request, or its refusal. What a view showed before
    /// that can still be seen.
    pub(in crate::server2) async fn ask(
        &mut self,
        message: impl FnOnce(u32) -> FromClient,
    ) -> Tested<Result<ToClient, Failed>> {
        self.asked += 1;
        self.tell(message(self.asked));
        let mut heard = self.until(is_answer).await?;
        let answer = heard.pop().ok_or("no answer")?;
        for one in heard.into_iter().rev() {
            self.came.push_front(one);
        }
        Ok(match answer {
            ToClient::Failed(no) => Err(no),
            other => Ok(other),
        })
    }

    /// Ask for a change, whatever becomes of it.
    pub(in crate::server2) fn tell_apply(&mut self, request: &Request) -> Tested {
        self.asked += 1;
        self.tell(change(request, self.asked)?);
        Ok(())
    }

    pub(in crate::server2) async fn apply(
        &mut self,
        request: &Request,
    ) -> Tested<Result<wire::Applied, Failed>> {
        let change = change(request, self.asked + 1)?;
        Ok(match self.ask(|_| change).await? {
            Ok(ToClient::AppliedOk(done)) => Ok(*done.applied),
            Ok(other) => return Err(format!("no answer: {other:?}").into()),
            Err(no) => Err(no),
        })
    }

    pub(in crate::server2) fn here(&self, block: BlockKey) -> wire::BlockRef {
        self.host.with(|server, _| wire::BlockRef {
            host: wire::HostKey::from_bytes(*server.known.host().as_bytes()),
            block: wire::BlockKey::from_bytes(*block.as_bytes()),
        })
    }

    pub(in crate::server2) async fn view(
        &mut self,
        block: BlockKey,
    ) -> Tested<Result<StreamId, Failed>> {
        let block = self.here(block);
        let opened = self.ask(|request| view(block, request)).await?;
        Ok(match opened {
            Ok(ToClient::ViewOpened(opened)) => Ok(opened.stream),
            Ok(other) => return Err(format!("no answer: {other:?}").into()),
            Err(no) => Err(no),
        })
    }

    pub(in crate::server2) fn types(&self, stream: StreamId, text: &'static str) {
        self.tell(ask::Input {
            stream,
            seq: 1,
            format: 0,
            act: wire::Act::Typed,
            bytes: wire::Data(text.into()),
        });
    }

    /// What it was put out, answered and refused, and how its views ended.
    pub(in crate::server2) fn seen(&mut self) -> Tested<Vec<String>> {
        Ok(self.heard()?.iter().filter_map(line).collect())
    }

    /// The same, once it is so many.
    pub(in crate::server2) async fn sees(&mut self, count: usize) -> Tested<Vec<String>> {
        let mut seen = Vec::new();
        while seen.len() < count {
            let heard = self.until(|one| line(one).is_some()).await?;
            seen.extend(heard.last().and_then(line));
        }
        Ok(seen)
    }
}

fn line(one: &ToClient) -> Option<String> {
    match one {
        ToClient::Output(out) => Some(String::from_utf8_lossy(&out.bytes.0).into_owned()),
        ToClient::ViewEnd(end) => Some(format!("{:?}", end.why)),
        ToClient::ViewRefused(no) => Some(no.message.clone()),
        ToClient::BlockResult(_) => Some("a result".to_owned()),
        ToClient::Failed(no) => Some(format!("refused: {}", why(no))),
        _ => None,
    }
}

pub(in crate::server2) fn change(request: &Request, request_id: u32) -> Tested<FromClient> {
    let options = request.options().iter();
    let options: Vec<_> = options
        .map(|options| wire::Opaque::new(&options.format, options.bytes.clone()))
        .collect();
    let apply = ask::Apply {
        request_id,
        caller: None,
        operation: wire::OperationId::from_bytes(OsKeys.fresh()),
        op: Box::new(same(request.op())?),
        options: (!options.is_empty()).then_some(options),
        asked_by: None,
    };
    Ok(apply.into())
}

pub(in crate::server2) fn view(block: wire::BlockRef, request_id: u32) -> FromClient {
    let open = ask::ViewOpen {
        request_id,
        caller: None,
        block,
        output: "screen".to_owned(),
        formats: vec!["text/plain".to_owned()],
        size: None,
        after_log: None,
        after_run: None,
        after: None,
        only_looks: None,
        up: None,
        answers: None,
        scale: None,
        gives_way: None,
        asked_by: None,
    };
    open.into()
}

pub(in crate::server2) fn read(block: wire::BlockRef, request_id: u32) -> FromClient {
    let read = ask::BlockRead {
        request_id,
        caller: None,
        to: Box::new(ask::Target::Block(block)),
        method: "text".to_owned(),
        args: wire::Opaque::new("text/plain", Vec::new()),
        asked_by: None,
    };
    read.into()
}

pub(in crate::server2) fn send(block: wire::BlockRef, request_id: u32) -> FromClient {
    let send = ask::SendInput {
        request_id,
        caller: None,
        operation: wire::OperationId::from_bytes(OsKeys.fresh()),
        block,
        act: wire::Act::Program,
        input: wire::Opaque::new("text/plain", &b"sent"[..]),
        quiet_ms: None,
        for_reader: None,
        run: None,
        asked_by: None,
    };
    send.into()
}

/// Take the keyboard, for an hour at most.
pub(in crate::server2) fn lease_an_hour(block: wire::BlockRef, request_id: u32) -> FromClient {
    match lease(block, request_id) {
        FromClient::LeaseClaim(claim) => ask::LeaseClaim {
            for_ms: Some(3_600_000),
            ..claim
        }
        .into(),
        other => other,
    }
}

pub(in crate::server2) fn lease(block: wire::BlockRef, request_id: u32) -> FromClient {
    let lease = ask::LeaseClaim {
        request_id,
        caller: None,
        block,
        claim: Hold::Take,
        for_ms: None,
        asked_by: None,
    };
    lease.into()
}

pub(in crate::server2) fn size(block: wire::BlockRef, request_id: u32) -> FromClient {
    let size = ask::SizeClaim {
        request_id,
        caller: None,
        block,
        claim: Hold::Take,
        asked_by: None,
    };
    size.into()
}

/// Everything that names a block, beside a change of the records.
pub(in crate::server2) const NAMES_A_BLOCK: [fn(wire::BlockRef, u32) -> FromClient; 5] =
    [view, read, send, lease, size];

pub(in crate::server2) fn why(no: &Failed) -> String {
    let refusal = no.refusal.as_ref();
    refusal.map_or_else(String::new, |refusal| refusal.reason.clone())
}

pub(in crate::server2) fn reason<T>(answer: Result<T, Failed>) -> String {
    answer.map_or_else(|no| why(&no), |_| "done".to_owned())
}

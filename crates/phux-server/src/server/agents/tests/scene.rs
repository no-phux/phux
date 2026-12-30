//! A pane with a session in it, an agent that the test plays, and those who
//! talk with it.

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_client_core::blocks::{Opening, Request};
use phux_core::block::{BlockKey, CloseTarget, FlavorRef, Opaque, PlaceAt, Why};
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::agent::{About, Fresh};
use phux_protocol::v2::client::{self as ask, FromClient};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::v2::talk::{
    CONVERSATION, Change, Chunk, Cut, STOP, STOP_ARGS, TALK, TELL, TELL_ARGS,
};
use phux_resource::creator::{Local, Status};
use phux_talk::{Far, Heard, NoService, Talk, pair};
use serde_json::{Value, json};
use tokio::task::LocalSet;

use super::super::reach::Reach;
use super::super::{Agents, CREATOR, Hears as _, OPTIONS, SESSION, lock, ready};
use crate::policy::testing::{parse_scopes, scoped_grant};
use crate::server::rights::tests::guest::{Guest, LINE, Place, Tested, same, why};

/// Play it on a clock that goes on as [`seconds`] says.
pub(super) fn played(play: impl Future<Output = Tested>) -> Tested {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()?;
    LocalSet::new().block_on(&runtime, play)
}

/// Until everyone has done what there is to do.
pub(super) async fn a_moment() {
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
}

/// Second after second, each with all that it brings.
pub(super) async fn seconds(count: u64) {
    for _ in 0..count {
        tokio::time::advance(Duration::from_secs(1)).await;
        a_moment().await;
    }
}

/// The agent that a test plays.
#[derive(Debug)]
pub(super) struct Played {
    /// Where it is found now.
    found: Mutex<Result<u8, NoService>>,
    /// It is only read.
    pub(super) is_mute: Mutex<bool>,
    looked: Mutex<usize>,
    /// The sessions that were followed.
    started: Mutex<Vec<String>>,
    /// Those of them that were still to begin.
    begun: Mutex<Vec<Fresh>>,
    /// The other ends of the talks that the test did not take yet.
    lines: Mutex<Vec<Far>>,
}

impl Played {
    pub(super) fn is_found(&self, found: Result<u8, NoService>) {
        *lock(&self.found) = found;
    }

    pub(super) fn looked(&self) -> usize {
        *lock(&self.looked)
    }

    pub(super) fn started(&self) -> Vec<String> {
        lock(&self.started).clone()
    }

    pub(super) fn begun(&self) -> Vec<Fresh> {
        lock(&self.begun).clone()
    }

    pub(super) fn last_far(&self) -> Option<Far> {
        lock(&self.lines).pop()
    }

    pub(super) async fn next_far(&self) -> Far {
        loop {
            if let Some(far) = self.last_far() {
                return far;
            }
            a_moment().await;
        }
    }
}

impl Reach for Arc<Played> {
    type Service = u8;

    fn takes_words(&self, _: &u8) -> bool {
        !*lock(&self.is_mute)
    }

    fn find(&self, _: BlockKey, about: &About) -> Local<Result<u8, NoService>> {
        assert_eq!(about.provider, "test");
        *lock(&self.looked) += 1;
        ready(*lock(&self.found))
    }

    fn start(&self, _: u8, session: &str, fresh: Option<Fresh>) -> (Talk, Heard) {
        let (talk, heard, far) = pair();
        lock(&self.begun).extend(fresh);
        lock(&self.started).push(session.to_owned());
        lock(&self.lines).push(far);
        (talk, heard)
    }
}

pub(super) struct Scene {
    pub(super) place: Place,
    pub(super) agent: Arc<Played>,
    pub(super) agents: Arc<Agents<Arc<Played>>>,
    /// The block that the agent runs in.
    pub(super) pane: BlockKey,
    /// How many records were added, as each is an operation of its own.
    recorded: Cell<u8>,
}

impl Scene {
    pub(super) async fn new() -> Tested<Self> {
        let place = Place::new().await?;
        let agent = Arc::new(Played {
            found: Mutex::new(Ok(1)),
            is_mute: Mutex::default(),
            looked: Mutex::default(),
            started: Mutex::default(),
            begun: Mutex::default(),
            lines: Mutex::default(),
        });
        let settings = place.host.with(|server, _| server.settings.clone());
        let agents = Arc::new(Agents::new(settings, agent.clone()));
        place
            .host
            .with(|server, _| server.agents.tells(agents.clone()));
        place.hold(CREATOR, agents.clone()).await?;
        let pane = place.block(LINE, place.ours).await?;
        Ok(Self {
            place,
            agent,
            agents,
            pane,
            recorded: Cell::new(0),
        })
    }

    /// A session in the pane, once the server knows what can be done with it.
    pub(super) async fn session(&self, native_id: &str) -> Tested<BlockKey> {
        let about = json!({"provider": "test", "native_id": native_id});
        self.session_of(&about, self.pane).await
    }

    pub(super) async fn session_of(&self, about: &Value, pane: BlockKey) -> Tested<BlockKey> {
        let made_by = FlavorRef {
            creator: CREATOR.parse()?,
            flavor: SESSION.parse()?,
            from: None,
            base: None,
        };
        let options = Opaque {
            format: OPTIONS.into(),
            bytes: serde_json::to_vec(about)?.into(),
        };
        let mut opening = Opening::new(made_by, options);
        opening.block.bound_to = Some(pane);
        let at = PlaceAt::Detached {
            session: self.place.ours,
            why: Why::NoView,
        };
        let mut owner = self.owner();
        let made = owner.apply(&Request::open(&opening, at, None)).await?;
        let made = made.map_err(|no| no.message)?;
        a_moment().await;
        same(&made.blocks.first().ok_or("no block")?.block.block)
    }

    pub(super) fn owner(&self) -> Guest {
        self.place.join(&crate::policy::ConnectionGrant::owner())
    }

    /// The agent says that this one is over.
    pub(super) async fn ends(&self, session: BlockKey) -> Tested {
        self.records(session, "session_end").await
    }

    /// Whoever runs the agent adds a record of this kind.
    pub(super) async fn records(&self, session: BlockKey, kind: &str) -> Tested {
        let mut owner = self.owner();
        let records = json!({"type": kind, "data": {}}).to_string();
        let args = wire::Opaque::new(super::super::RECORDS, records);
        let to = owner.here(session);
        self.recorded.set(self.recorded.get() + 1);
        let operation = 99 + self.recorded.get();
        let ended = owner.ask(|id| call(id, to, "add", args, operation));
        let ended = ended.await?;
        ended.map_err(|no| no.message)?;
        a_moment().await;
        Ok(())
    }

    /// What everyone is told of the session, or of the block it is in.
    pub(super) fn status(&self, block: BlockKey) -> Status {
        self.place
            .host
            .with(|server, _| server.registry.status(block))
    }

    pub(super) async fn closes(&self, block: BlockKey) -> Tested {
        let gone = Request::close(CloseTarget::Block(block), 0);
        let gone = self.owner().apply(&gone).await?;
        gone.map_err(|no| no.message)?;
        a_moment().await;
        Ok(())
    }

    /// Whether everyone is told that one can talk with it.
    pub(super) fn offer(&self, session: BlockKey) -> Option<Value> {
        self.status(session).detail?.get("talk").cloned()
    }

    /// Nothing reads the agent's conversations from now on.
    pub(super) async fn turns_off(&self) {
        self.agent.is_found(Err(NoService::NoApi));
        self.agents.may_be_reached();
        a_moment().await;
    }

    /// The other end of the last talk that began.
    pub(super) fn far(&self) -> Tested<Far> {
        Ok(self.agent.last_far().ok_or("nobody talks")?)
    }

    /// One who may look at it and type into it.
    pub(super) fn person(&self, session: BlockKey) -> Tested<One> {
        self.one(&["observe,input@global"], session)
    }

    pub(super) fn one(&self, scopes: &[&str], session: BlockKey) -> Tested<One> {
        let grant = scoped_grant(&parse_scopes(scopes), None)?;
        Ok(One {
            guest: self.place.join(&grant),
            session,
            pane: self.pane,
            stream: None,
            part: Vec::new(),
        })
    }
}

/// One who talks with the agent.
pub(super) struct One {
    pub(super) guest: Guest,
    pub(super) session: BlockKey,
    pub(super) pane: BlockKey,
    stream: Option<StreamId>,
    /// A picture that is not whole yet.
    part: Vec<u8>,
}

/// What a client draws.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Seen {
    Cut(Cut),
    Changes(Vec<Change>),
    /// There is nothing more to see, and maybe why.
    Ended(Option<String>),
}

/// What a call answers, or the word it is refused with and the sentence.
pub(super) type Answered = Result<Value, (String, String)>;

impl One {
    /// Look at the conversation, until it is there or refused.
    pub(super) async fn looks(&mut self) -> Tested {
        let no = self.opens().await?;
        if let Some(no) = no {
            return Err(no.into());
        }
        a_moment().await;
        Ok(())
    }

    /// Why it may not look, if that is so.
    pub(super) async fn opens(&mut self) -> Tested<Option<String>> {
        let block = self.guest.here(self.session);
        Ok(match self.guest.ask(|id| view(id, block)).await? {
            Ok(ToClient::ViewOpened(opened)) => {
                self.stream = Some(opened.stream);
                None
            }
            Ok(other) => return Err(format!("{other:?}").into()),
            Err(no) => Some(why(&no)),
        })
    }

    pub(super) fn sees(&mut self) -> Tested<Vec<Seen>> {
        let mut seen = Vec::new();
        for one in self.guest.heard()? {
            seen.extend(match one {
                ToClient::CutChunk(part) if Some(part.stream) == self.stream => {
                    self.part.extend_from_slice(&part.bytes.0);
                    None
                }
                ToClient::CutReady(_) => {
                    let whole = std::mem::take(&mut self.part);
                    Some(Seen::Cut(serde_json::from_slice(&whole)?))
                }
                ToClient::Output(out) => {
                    let chunk: Chunk = serde_json::from_slice(&out.bytes.0)?;
                    Some(Seen::Changes(chunk.changes))
                }
                ToClient::ViewEnd(end) => Some(Seen::Ended(end.message)),
                _ => None,
            });
        }
        Ok(seen)
    }

    /// The questions that the session asks, as it is told of them.
    pub(super) fn asks(&self) -> Vec<(String, u64)> {
        let asks = self
            .guest
            .host
            .with(|server, _| server.registry.asks(self.session));
        let asks = asks.iter();
        asks.map(|ask| (ask.id.as_str().to_owned(), ask.revision))
            .collect()
    }

    pub(super) async fn tells(&mut self, operation: u8, text: &str) -> Tested<Answered> {
        let args = json!({"pane": self.pane, "text": text});
        self.calls(TELL, TELL_ARGS, &args, operation).await
    }

    pub(super) async fn stops(&mut self, operation: u8) -> Tested<Answered> {
        let args = json!({"pane": self.pane});
        self.calls(STOP, STOP_ARGS, &args, operation).await
    }

    async fn calls(
        &mut self,
        method: &str,
        format: &str,
        args: &Value,
        operation: u8,
    ) -> Tested<Answered> {
        let args = wire::Opaque::new(format, serde_json::to_vec(args)?);
        let to = self.guest.here(self.session);
        let said = self.guest.ask(|id| call(id, to, method, args, operation));
        Ok(match said.await? {
            Ok(ToClient::BlockResult(said)) => Ok(serde_json::from_slice(&said.result.bytes)?),
            Ok(other) => return Err(format!("{other:?}").into()),
            Err(no) => Err(words(&no)),
        })
    }

    /// Answer a question with yes. Gives the verdict, or why it is refused.
    pub(super) async fn answers(&mut self, ask: &str, revision: u64) -> Tested<String> {
        let answer = ask::AskAnswer {
            request_id: 0,
            caller: None,
            block: self.guest.here(self.session),
            ask: same(&ask)?,
            revision,
            operation: wire::OperationId::from_bytes(phux_core::FreshKeys::fresh(
                &mut crate::state::OsKeys,
            )),
            reply: Box::new(wire::Private(wire::Open::Known(wire::Reply::Confirm(true)))),
            asked_by: None,
        };
        let said = self.guest.ask(|request_id| {
            ask::AskAnswer {
                request_id,
                ..answer
            }
            .into()
        });
        Ok(match said.await? {
            Ok(ToClient::Answered(said)) => format!("{:?}", said.verdict),
            Ok(other) => return Err(format!("{other:?}").into()),
            Err(no) => why(&no),
        })
    }
}

fn words(no: &Failed) -> (String, String) {
    (why(no), no.message.clone())
}

fn view(request_id: u32, block: wire::BlockRef) -> FromClient {
    let open = ask::ViewOpen {
        request_id,
        caller: None,
        block,
        output: CONVERSATION.to_owned(),
        formats: vec![TALK.to_owned()],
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

fn call(
    request_id: u32,
    to: wire::BlockRef,
    method: &str,
    args: wire::Opaque,
    operation: u8,
) -> FromClient {
    let call = ask::BlockCall {
        request_id,
        caller: None,
        to: Box::new(ask::Target::Block(to)),
        method: method.to_owned(),
        args,
        operation: wire::OperationId::from_bytes([operation; 16]),
        confirm: None,
        within_ms: None,
        asked_by: None,
    };
    call.into()
}

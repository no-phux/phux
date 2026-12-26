//! A client: protocol 2 on a socket, and the records and requests every 2.0
//! client has from [`phux_client_core::blocks`].

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Instant;

use bytes::{Bytes, BytesMut};
use phux_client_core::blocks::{
    At, BlockRead, Change, Heard, Live, Mirror, Read, Request, SessionView, Update,
};
use phux_core::block::{BlockKey, HostKey};
use phux_core::{OperationId, SessionKey};
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::{DeliveryKind, EndWhy, ToClient};
use phux_protocol::v2::terminal::{Detail, Occupant};
use phux_protocol::wire::framing::split_frame;
use serde::Serialize;
use serde::de::DeserializeOwned;

mod hands;

use crate::server::{SOON, until};

/// A record of one side as the other's: they are the same JSON.
#[track_caller]
pub fn same<T: DeserializeOwned>(record: &impl Serialize) -> T {
    serde_json::from_value(serde_json::to_value(record).unwrap()).unwrap()
}

/// What a view got.
#[derive(Debug, Default)]
pub struct Screen {
    /// Everything since the newest picture, that one included.
    pub bytes: Vec<u8>,
    pub size: Option<wire::Size>,
    format: String,
    pub cuts: u32,
    /// Its output shows only its newest.
    is_newest: bool,
    ready: bool,
    last: u64,
    pub end: Option<EndWhy>,
}

/// A picture of an output that shows only its newest.
#[derive(Debug)]
pub struct Newest {
    pub stream: StreamId,
    pub version: u64,
    pub format: String,
    pub body: Vec<u8>,
}

impl Screen {
    /// The picture that has just come, if every one is by itself.
    fn newest(&self, stream: StreamId) -> Option<Newest> {
        self.is_newest.then(|| Newest {
            stream,
            version: self.last,
            format: self.format.clone(),
            body: self.bytes.clone(),
        })
    }

    /// How far it is, and the end of it.
    fn brief(&self) -> String {
        let tail = String::from_utf8_lossy(&self.bytes[self.bytes.len().saturating_sub(300)..]);
        let (cuts, last, ready, end) = (self.cuts, self.last, self.ready, self.end);
        format!("cuts {cuts}, last {last}, ready {ready}, end {end:?}, ... {tail:?}")
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

pub struct Client {
    stream: UnixStream,
    bytes: BytesMut,
    asked: u32,
    typed: u64,
    pub id: u32,
    pub host: HostKey,
    pub session: Option<SessionKey>,
    /// The session it watches.
    pub mirror: Mirror,
    changes: Vec<Change>,
    pub views: BTreeMap<StreamId, Screen>,
    /// What came of outputs that show only their newest, oldest first.
    pub newest: VecDeque<Newest>,
    /// What creators said of their own: the block, the name and the body.
    pub said: Vec<(BlockKey, String, wire::Opaque)>,
    /// What was last told to run in each block.
    pub occupants: BTreeMap<BlockKey, Occupant>,
    /// Refusals of what was put into views.
    pub refused: Vec<wire::server::ViewRefused>,
    /// Bytes read so far.
    pub read: usize,
    /// All output of every view, without the pictures.
    pub output: Vec<u8>,
}

impl Client {
    pub fn new(socket: &Path) -> Self {
        Self::greets(socket, ask::Hello::new("a test"))
    }

    /// One that says it only looks.
    pub fn that_looks(socket: &Path) -> Self {
        let mut hello = ask::Hello::new("a test");
        hello.only_looks = Some(true);
        Self::greets(socket, hello)
    }

    /// One of the server on `computer`, over a way through the one on `socket`.
    pub fn through(socket: &Path, computer: &str, hello: ask::Hello) -> Self {
        let mut client = Self::silent(socket);
        client.send(ask::To {
            request_id: 1,
            computer: computer.to_owned(),
        });
        let said = client.hear();
        assert!(matches!(said, ToClient::Done(_)), "{said:?}");
        client.greet(hello);
        client
    }

    fn greets(socket: &Path, hello: ask::Hello) -> Self {
        let mut client = Self::silent(socket);
        client.greet(hello);
        client
    }

    /// One that has said nothing yet.
    pub fn silent(socket: &Path) -> Self {
        // The file is there a moment before anyone listens.
        let stream = until("a server", || UnixStream::connect(socket).ok());
        stream.set_read_timeout(Some(SOON)).unwrap();
        Self {
            stream,
            bytes: BytesMut::new(),
            asked: 0,
            typed: 0,
            id: 0,
            host: HostKey::from_bytes([0; 16]),
            session: None,
            mirror: Mirror::new(),
            changes: Vec::new(),
            views: BTreeMap::new(),
            newest: VecDeque::new(),
            said: Vec::new(),
            occupants: BTreeMap::new(),
            refused: Vec::new(),
            read: 0,
            output: Vec::new(),
        }
    }

    fn greet(&mut self, hello: ask::Hello) {
        self.send(hello);
        let ToClient::HelloOk(hello) = self.hear() else {
            panic!("no welcome");
        };
        self.id = hello.client;
        self.host = HostKey::from_bytes(*hello.host.as_bytes());
    }

    /// What the server says last, before it hangs up.
    pub fn last_words(&mut self) -> String {
        loop {
            match self.hear() {
                ToClient::Detached(said) => return said.message.unwrap_or_default(),
                ToClient::Failed(said) => return said.message,
                _ => {}
            }
        }
    }

    /// Whether the server has hung up, once it did or a while went by.
    pub fn is_over(&mut self) -> bool {
        matches!(self.stream.read(&mut [0; 1024]), Ok(0) | Err(_))
    }

    pub fn send(&mut self, message: impl Into<FromClient>) {
        assert!(self.still_sends(message), "the server is there");
    }

    /// Whether the server still takes it.
    fn still_sends(&mut self, message: impl Into<FromClient>) -> bool {
        let mut out = BytesMut::new();
        message.into().encode(&mut out).unwrap();
        self.stream.write_all(&out).is_ok()
    }

    /// Keep the writing side open, but refuse everything the server writes.
    pub fn stop_reading(&self) {
        self.stream
            .shutdown(std::net::Shutdown::Read)
            .expect("stop reading");
    }

    fn frame(&mut self) -> Bytes {
        loop {
            if let Some(frame) = split_frame(&mut self.bytes).unwrap() {
                return frame.freeze();
            }
            let mut some = [0; 16 * 1024];
            let n = self.stream.read(&mut some).unwrap_or_else(|why| {
                let views = self.views.iter().map(|(id, view)| (id, view.brief()));
                panic!(
                    "nothing more comes: {why}\n{:#?}",
                    views.collect::<Vec<_>>()
                );
            });
            assert_ne!(n, 0, "the server hung up");
            self.read += n;
            self.bytes.extend_from_slice(&some[..n]);
        }
    }

    /// The next message, after keeping what it says.
    pub fn hear(&mut self) -> ToClient {
        let frame = self.frame();
        let wire::FromServer::Client(message) = wire::FromServer::decode(&frame).unwrap() else {
            panic!("that is for creators");
        };
        self.keep(&message);
        message
    }

    /// Hear until it is so.
    pub fn until(&mut self, what: &str, so: impl Fn(&Self) -> bool) {
        let end = Instant::now() + SOON;
        while !so(self) {
            assert!(Instant::now() < end, "never: {what}");
            self.hear();
        }
    }

    fn keep(&mut self, message: &ToClient) {
        match message {
            ToClient::EventSent(event) => self.event(event),
            ToClient::ViewOpened(view) => {
                let is_newest = view.delivery == DeliveryKind::Snapshot;
                let screen = Screen {
                    is_newest,
                    ..Screen::default()
                };
                self.views.insert(view.stream, screen);
            }
            ToClient::CutBegin(cut) => {
                let view = self.views.get_mut(&cut.stream).unwrap();
                assert_eq!(cut.cut, view.cuts + 1);
                *view = Screen {
                    size: cut.size.clone(),
                    format: cut.format.as_str().to_owned(),
                    cuts: cut.cut,
                    is_newest: view.is_newest,
                    last: cut.after,
                    ..Screen::default()
                };
            }
            ToClient::CutChunk(chunk) => {
                let view = self.views.get_mut(&chunk.stream).unwrap();
                assert!(!view.ready);
                view.bytes.extend_from_slice(&chunk.bytes.0);
            }
            ToClient::CutReady(cut) => {
                let view = self.views.get_mut(&cut.stream).unwrap();
                view.ready = true;
                self.newest.extend(view.newest(cut.stream));
            }
            ToClient::Output(output) => {
                let view = self.views.get_mut(&output.stream).unwrap();
                assert!(view.ready, "output in the middle of a picture");
                assert_eq!((output.cut, output.seq), (view.cuts, view.last + 1));
                view.last = output.seq;
                self.output.extend_from_slice(&output.bytes.0);
                view.bytes.extend_from_slice(&output.bytes.0);
            }
            ToClient::ViewEnd(end) => self.views.get_mut(&end.stream).unwrap().end = Some(end.why),
            ToClient::ViewRefused(refused) => self.refused.push(refused.clone()),
            _ => {}
        }
    }

    fn event(&mut self, event: &wire::server::EventSent) {
        let session = event
            .session
            .map(|key| SessionKey::from_bytes(*key.as_bytes()));
        if session.is_none() || session != self.session {
            return;
        }
        if let Some(wire::Change::Custom { block, name }) = event.event.change.known() {
            let body = event.body.clone().unwrap();
            self.said.push((same(block), name.clone(), body));
        }
        if let Some(wire::Change::Status { block, status }) = event.event.change.known()
            && let Some(detail) = &status.detail
            && let Some(occupant) = same::<Detail>(detail).occupant
        {
            self.occupants.insert(same(block), occupant);
        }
        self.changes
            .extend(change(event.event.change.known().unwrap()));
        if event.more == Some(true) {
            return;
        }
        let at = match (event.view, event.live) {
            (Some(view), None) => At::View(view),
            (None, Some(live)) => At::Live(live),
            both => panic!("one number, not {both:?}"),
        };
        let Some(server) = self.mirror.view().map(SessionView::server) else {
            // It watched before it read, so the read has this.
            self.changes.clear();
            return;
        };
        let update = Update {
            server,
            at,
            changes: std::mem::take(&mut self.changes),
        };
        let heard = self.mirror.update(update);
        assert_ne!(heard, Heard::ReadAgain, "an event was missed");
    }

    /// Ask, and hear until the answer to that. `Err` has its message.
    pub fn ask(
        &mut self,
        message: impl FnOnce(u32) -> FromClient,
    ) -> Result<ToClient, wire::server::Failed> {
        self.asked += 1;
        let id = self.asked;
        self.send(message(id));
        loop {
            let answer = self.hear();
            let answers = match &answer {
                ToClient::Failed(failed) if failed.request_id == Some(id) => {
                    return Err(failed.clone());
                }
                ToClient::AppliedOk(ok) => ok.request_id,
                ToClient::Done(ok) => ok.request_id,
                ToClient::HostViewed(ok) => ok.request_id,
                ToClient::SessionViewed(ok) => ok.request_id,
                ToClient::Flavors(ok) => ok.request_id,
                ToClient::Creators(ok) => ok.request_id,
                ToClient::ViewOpened(ok) => ok.request_id,
                ToClient::Answered(ok) => ok.request_id,
                ToClient::BlockResult(ok) => ok.request_id,
                ToClient::DataValue(ok) => ok.request_id,
                _ => continue,
            };
            assert_eq!(answers, id);
            return Ok(answer);
        }
    }

    pub fn host_view(&mut self) -> wire::HostView {
        let asked = |request_id| {
            let read = ask::HostRead {
                request_id,
                caller: None,
                asked_by: None,
            };
            read.into()
        };
        let ToClient::HostViewed(answer) = self.ask(asked).unwrap() else {
            panic!("that is no answer");
        };
        *answer.view
    }

    /// Watch a session from now on.
    pub fn watch(&mut self, session: SessionKey) {
        self.session = Some(session);
        let host = wire::HostKey::from_bytes(*self.host.as_bytes());
        let key = wire::SessionKey::from_bytes(*session.as_bytes());
        let to = wire::Subscription {
            host: true,
            every_session: false,
            sessions: vec![wire::SessionOn { host, session: key }],
            blocks: Vec::new(),
        };
        let subscribe = |request_id| {
            let subscribe = ask::Subscribe {
                request_id,
                caller: None,
                to: Box::new(to),
                asked_by: None,
            };
            subscribe.into()
        };
        self.ask(subscribe).unwrap();
        let read = self.read();
        assert_eq!(self.mirror.read(read), Heard::Changed);
    }

    /// Its session as it is now.
    pub fn read(&mut self) -> Read {
        let session = same(&self.session.unwrap());
        let asked = |request_id| {
            let read = ask::SessionRead {
                request_id,
                caller: None,
                session,
                host: None,
                asked_by: None,
            };
            read.into()
        };
        let ToClient::SessionViewed(answer) = self.ask(asked).unwrap() else {
            panic!("that is no answer");
        };
        let view = *answer.view;
        let blocks = view.blocks.iter();
        Read {
            host: same(&view.host),
            server: same(&view.server),
            view: view.view,
            live: view.live,
            session: same(&view.session),
            tabs: same(&view.tabs),
            blocks: blocks.map(block).collect(),
            closes: same(&view.closes),
            left: same(&view.left),
        }
    }

    pub fn apply(
        &mut self,
        operation: OperationId,
        request: &Request,
    ) -> Result<wire::Applied, wire::server::Failed> {
        let options: Vec<wire::Opaque> = request
            .options()
            .iter()
            .map(|options| wire::Opaque::new(&options.format, options.bytes.clone()))
            .collect();
        let op = Box::new(same(request.op()));
        let asked = |request_id| {
            let apply = ask::Apply {
                request_id,
                caller: None,
                operation: same(&operation),
                op,
                options: (!options.is_empty()).then_some(options),
                asked_by: None,
            };
            apply.into()
        };
        match self.ask(asked)? {
            ToClient::AppliedOk(answer) => Ok(*answer.applied),
            other => panic!("that is no answer: {other:?}"),
        }
    }

    /// Ask for something that must be done.
    pub fn done(&mut self, request: &Request) -> wire::Applied {
        let operation = OperationId::from_bytes(rand_bytes());
        self.apply(operation, request).unwrap()
    }

    pub fn open_view(&mut self, block: BlockKey, size: Option<(u32, u32)>) -> StreamId {
        self.open_view_with(block, size, None)
    }

    /// With what it would say in `VIEW_UP`.
    pub fn open_view_with(
        &mut self,
        block: BlockKey,
        size: Option<(u32, u32)>,
        up: Option<Bytes>,
    ) -> StreamId {
        let block = wire::BlockRef {
            host: same(&self.host),
            block: same(&block),
        };
        let asked = |request_id| {
            let open = ask::ViewOpen {
                request_id,
                caller: None,
                block,
                output: "screen".to_owned(),
                formats: vec!["acme.better/1".to_owned(), "terminal.vt/1".to_owned()],
                size: size.map(cells),
                after_log: None,
                after_run: None,
                after: None,
                only_looks: size.is_none().then_some(true),
                up: up.map(wire::Data),
                answers: None,
                asked_by: None,
            };
            open.into()
        };
        let ToClient::ViewOpened(answer) = self.ask(asked).unwrap() else {
            panic!("that is no answer");
        };
        assert_eq!(answer.format, "terminal.vt/1");
        answer.stream
    }

    /// Hear until a view shows this.
    pub fn shows(&mut self, stream: StreamId, text: &str) {
        self.until(text, |client| client.views[&stream].text().contains(text));
    }
}

pub fn rand_bytes() -> [u8; 16] {
    *uuid::Uuid::new_v4().as_bytes()
}

fn cells((width, height): (u32, u32)) -> wire::Size {
    wire::Size {
        width,
        height,
        unit: wire::SizeUnit::Cells.into(),
        cell: None,
    }
}

fn block(view: &wire::BlockView) -> BlockRead {
    BlockRead {
        block: same(&view.block),
        live: Live {
            down: same(&view.down),
            status: same(&view.status),
            size: same(&view.size),
            lease: same(&view.lease),
            asks: same(&view.asks),
            finished: same(&view.finished),
            unseen: same(&view.unseen),
        },
    }
}

/// What a change on the wire is for the records a client keeps.
fn change(change: &wire::Change) -> Vec<Change> {
    use wire::Change as Told;
    let one = match change {
        Told::Session(session) => Change::Session(same(session)),
        Told::SessionGone => Change::SessionGone,
        Told::Tab(tab) => Change::Tab(same(tab)),
        Told::TabGone { tab } => Change::TabGone(same(tab)),
        Told::Block(block) => Change::Block(same(block)),
        Told::BlockGone { block, left } => {
            let left = left.iter().map(|left| Change::Left(same(left)));
            return std::iter::once(Change::BlockGone(same(block)))
                .chain(left)
                .collect();
        }
        Told::Closing(close) => Change::Closing(same(close)),
        Told::ClosingOver { close, .. } => Change::ClosingOver(same(close)),
        Told::Status { block, status } => Change::Status(same(block), Some(same(status))),
        Told::Unseen { block, unseen } => Change::Unseen(same(block), same(unseen)),
        Told::Finished { block, at } => Change::Finished(same(block), same(at)),
        Told::Size { block, size } => Change::Size(same(block), Some(same(size))),
        Told::Lease { block, lease } => Change::Lease(same(block), same(lease)),
        Told::Ask { block, ask } => Change::Ask(same(block), Box::new(same(ask))),
        Told::AskOver { block, ask } => Change::AskOver(same(block), same(ask)),
        Told::Down { block, down } => Change::Down(same(block), same(down)),
        // Nothing these records keep.
        Told::Other
        | Told::Custom { .. }
        | Told::Ending(_)
        | Told::EndingOver { .. }
        | Told::Owed(_)
        | Told::OwedSettled { .. } => return Vec::new(),
        other => panic!("nobody expects {other:?} here"),
    };
    vec![one]
}

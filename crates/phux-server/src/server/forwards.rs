//! Ports for a client elsewhere: the methods of [`phux_protocol::v2::forward`].
//!
//! What may be reached is decided as for 1.x, by the same code. A connection
//! and a listener are the client's that asked for them, and end with it.

mod listeners;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use phux_config::machine_policy::{Feature, MachinePolicy};
use phux_core::PrincipalId;
use phux_protocol::forward::ForwardSpec;
use phux_protocol::v2::forward as wire;
use phux_protocol::wire::frame::CommandResult;
use phux_resource::creator::CallFailed;
use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{Mutex, Notify};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::audited::actor;
use super::client::Client;
use super::host::{Host, Server};
use super::machine::{Answered, asked, json, opaque, refused};
use crate::audit::{self, Kind, Outcome};
use crate::creators::Method;
use crate::runtime::forward::stream::{ReadHalf, Stream, WriteHalf};
use crate::runtime::forward::{Target, connect, literal, target, unix_target};

use listeners::{Listener, Traffic};

/// How long a connection has to be made.
const DIALS: Duration = Duration::from_secs(10);
/// How long a client waits before it has to ask again.
const WAITS: Duration = Duration::from_secs(20);
/// When one that was never used is closed, and when any other.
const NEVER_USED: Duration = Duration::from_mins(1);
const IDLE: Duration = Duration::from_mins(5);

/// All that clients forward.
#[derive(Debug, Default)]
pub(super) struct Forwards {
    clients: BTreeMap<u32, Rc<Held>>,
    listeners: BTreeMap<u64, Listener>,
    /// The number given last, to a connection or a listener.
    last: u64,
}

/// What one client has.
#[derive(Debug)]
struct Held {
    open: RefCell<BTreeMap<u64, Rc<Open>>>,
    /// Each connection has one, also while it is made.
    seat: Rc<()>,
    news: RefCell<VecDeque<wire::News>>,
    is_news: Notify,
    /// Held by the one call that waits for news.
    listens: Mutex<()>,
}

/// A connection.
#[derive(Debug)]
struct Open {
    /// Where to, as the audit log names it.
    to: String,
    comes: Mutex<Way<ReadHalf>>,
    goes: Mutex<Way<WriteHalf>>,
    /// Pieces that are asked for or sent, and not answered.
    waits: [Cell<usize>; 2],
    received: Cell<u64>,
    sent: Cell<u64>,
    /// When it was used last, if it was.
    used: Cell<Option<Instant>>,
    /// Of the listener that took it.
    traffic: Option<Traffic>,
    over: CancellationToken,
    _seat: Rc<()>,
}

#[derive(Debug)]
struct Way<Half> {
    half: Half,
    is_over: bool,
}

impl Held {
    fn new() -> Self {
        Self {
            open: RefCell::default(),
            seat: Rc::new(()),
            news: RefCell::default(),
            is_news: Notify::new(),
            listens: Mutex::new(()),
        }
    }

    fn one(&self, id: u64) -> Result<Rc<Open>, CallFailed> {
        let open = self.open.borrow().get(&id).cloned();
        open.ok_or_else(|| not_open(id))
    }

    /// `None` when the client has all it may have.
    fn seat(&self) -> Option<Rc<()>> {
        (Rc::strong_count(&self.seat) <= wire::MOST_OPEN).then(|| self.seat.clone())
    }

    /// Tell the client, when it asks. What is over by then it need not know.
    fn tell(&self, news: wire::News) {
        let open = self.open.borrow();
        let mut waiting = self.news.borrow_mut();
        waiting.retain(|one| match one {
            wire::News::Accepted { id, .. } => open.contains_key(id),
            wire::News::Stopped { .. } => true,
        });
        waiting.push_back(news);
        self.is_news.notify_one();
    }

    async fn next(&self) -> Result<Option<wire::News>, CallFailed> {
        let Ok(_alone) = self.listens.try_lock() else {
            return Err(refused("this client waits for that already"));
        };
        let news = async {
            loop {
                if let Some(news) = self.news.borrow_mut().pop_front() {
                    return news;
                }
                self.is_news.notified().await;
            }
        };
        Ok(tokio::time::timeout(WAITS, news).await.ok())
    }
}

impl Open {
    fn new(stream: Stream, to: String, seat: Rc<()>, of: Option<Traffic>) -> Self {
        stream.set_nodelay();
        let (comes, goes) = stream.into_split();
        Self {
            to,
            comes: Mutex::new(Way::new(comes)),
            goes: Mutex::new(Way::new(goes)),
            waits: <[Cell<usize>; 2]>::default(),
            received: Cell::new(0),
            sent: Cell::new(0),
            used: Cell::new(None),
            traffic: of,
            over: CancellationToken::new(),
            _seat: seat,
        }
    }

    /// The next bytes, some at least unless none come for a while.
    async fn read(&self) -> Result<wire::Piece, String> {
        let mut way = self.comes.lock().await;
        let at = self.received.get();
        let mut bytes = Vec::new();
        if !way.is_over {
            bytes.resize(wire::MOST_BYTES, 0);
            let read = tokio::time::timeout(WAITS, way.half.read(&mut bytes)).await;
            let read = read.ok().transpose().map_err(|why| why.to_string())?;
            way.is_over = read == Some(0);
            bytes.truncate(read.unwrap_or(0));
        }
        self.received.set(at + bytes.len() as u64);
        if let Some(traffic) = &self.traffic {
            traffic.came(bytes.len());
        }
        Ok(wire::Piece {
            at,
            is_last: way.is_over,
            bytes: bytes.into(),
        })
    }

    async fn write(&self, piece: &wire::Piece) -> Result<(), String> {
        let mut way = self.goes.lock().await;
        if way.is_over || piece.at != self.sent.get() {
            return Err("its bytes came out of order".to_owned());
        }
        let written = async {
            way.half.write_all(&piece.bytes).await?;
            if piece.is_last {
                way.half.shutdown().await?;
            }
            std::io::Result::Ok(())
        };
        written.await.map_err(|why| why.to_string())?;
        way.is_over = piece.is_last;
        self.sent.set(piece.at + piece.bytes.len() as u64);
        drop(way);
        if let Some(traffic) = &self.traffic {
            traffic.went(piece.bytes.len());
        }
        Ok(())
    }

    /// Until nobody has used it for too long.
    async fn is_left(&self) {
        let since = Instant::now();
        loop {
            let used = self.used.get().map(|used| used + IDLE);
            let ends = used.unwrap_or(since + NEVER_USED);
            let is_busy = self.waits[1].get() > 0;
            let now = Instant::now();
            if ends <= now && !is_busy {
                return;
            }
            tokio::time::sleep_until(ends.max(now + DIALS)).await;
        }
    }
}

impl<Half> Way<Half> {
    const fn new(half: Half) -> Self {
        Self {
            half,
            is_over: false,
        }
    }
}

/// Whether a method has a bound of its own, and so takes none of the client's
/// other calls away.
pub(super) fn is_bounded(method: &str) -> bool {
    [wire::OPEN, wire::READ, wire::WRITE, wire::NEXT].contains(&method)
}

/// `client` asks it.
pub(super) async fn answer(host: &Host, client: u32, call: &Method) -> Answered {
    let held = host.with(|server, _| server.held(client));
    let held = held.ok_or_else(|| refused("its client left"))?;
    match call.name.as_str() {
        wire::CLOSE => {
            let ask: wire::Named = asked(call)?;
            end(host, client, ask.id, "closed");
            json(&())
        }
        wire::LIST => json(&host.with(|server, _| server.listed())),
        wire::STOP => {
            let ask: wire::Named = asked(call)?;
            json(&host.with(|server, _| server.stop_listener(client, ask.id))?)
        }
        wire::NEXT => json(&held.next().await?),
        wire::READ => {
            let ask: wire::Named = asked(call)?;
            let open = held.one(ask.id)?;
            let piece = used(host, client, ask.id, &open, 0, open.read()).await?;
            Ok(opaque(wire::BYTES, wire::came_bytes(&piece)))
        }
        wire::WRITE => {
            let sent = Some(&call.args).filter(|args| &*args.format == wire::BYTES);
            let sent = sent.and_then(|args| wire::read_sent(&args.bytes));
            let (id, piece) = sent.ok_or_else(|| refused("that is no piece of a connection"))?;
            let open = held.one(id)?;
            used(host, client, id, &open, 1, open.write(&piece)).await?;
            json(&())
        }
        wire::OPEN => {
            may_forward(host)?;
            json(&dial(host, client, &held, asked(call)?).await?)
        }
        wire::LISTEN => {
            may_forward(host)?;
            json(&listeners::listen(host, client, asked(call)?).await?)
        }
        wire::ANNOUNCE => {
            may_forward(host)?;
            let spec: ForwardSpec = asked(call)?;
            json(&host.with(|server, _| server.announce_listener(client, spec))?)
        }
        other => Err(refused(format!("no method {other}"))),
    }
}

/// Whether the person's config, and whoever manages this computer, let clients
/// forward ports.
fn may_forward(host: &Host) -> Result<(), CallFailed> {
    let is_on = host.with(|server, _| server.settings.now().forward.tcp);
    if !is_on {
        let why = "TCP forwarding is turned off on this server (`[forward] tcp = false`)";
        return Err(refused(why));
    }
    let locked = MachinePolicy::read().refusal(Feature::Forwarding);
    locked.map_or(Ok(()), |why| Err(refused(why)))
}

/// Use a connection in one of its two ways. It is over when that fails.
async fn used<T>(
    host: &Host,
    client: u32,
    id: u64,
    open: &Open,
    way: usize,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, CallFailed> {
    let waits = &open.waits[way];
    if waits.get() >= wire::AT_ONCE {
        let most = wire::AT_ONCE;
        return Err(refused(format!("{most} pieces of {id} wait already")));
    }
    waits.set(waits.get() + 1);
    let done = open.over.run_until_cancelled(work).await;
    waits.set(waits.get() - 1);
    open.used.set(Some(Instant::now()));
    match done {
        Some(Ok(done)) => Ok(done),
        Some(Err(why)) => {
            end(host, client, id, "error");
            Err(refused(format!("connection {id} ended: {why}")))
        }
        None => Err(not_open(id)),
    }
}

fn not_open(id: u64) -> CallFailed {
    refused(format!("no connection {id} is open"))
}

/// What 1.x would have answered, as a refusal.
fn said(why: CommandResult) -> CallFailed {
    match why {
        CommandResult::Error { message, .. } => refused(message),
        _ => refused("that can't be forwarded"),
    }
}

/// Connect for `client`, and answer the number.
async fn dial(host: &Host, client: u32, held: &Held, to: wire::Reach) -> Result<u64, CallFailed> {
    let allow = host.with(|server, _| server.settings.now().forward.allow);
    let (to, target) = match to {
        wire::Reach::Tcp { host, port } => (literal(&host, port), target(&host, port, &allow)),
        wire::Reach::Unix(path) => (format!("unix:{path}"), unix_target(&path, &allow)),
    };
    let to = to.escape_debug().to_string();
    let target = target.map_err(|no| {
        host.with(|server, _| {
            let detail = json!({"client": client});
            record(
                server.clients.get(&client),
                Kind::ForwardOpen,
                wire::OPEN,
                &to,
                Outcome::Denied,
                detail,
            );
        });
        said(no)
    })?;
    let seat = held.seat().ok_or_else(|| {
        let most = wire::MOST_OPEN;
        refused(format!(
            "this client has {most} connections open; close one"
        ))
    })?;
    let stream = connected(&to, target).await?;
    host.with(|server, _| {
        let open = Open::new(stream, to.clone(), seat, None);
        let id = server.keep_open(host, client, open);
        let id = id.ok_or_else(|| refused("its client left"))?;
        let detail = json!({"client": client, "forward": id});
        record(
            server.clients.get(&client),
            Kind::ForwardOpen,
            wire::OPEN,
            &to,
            Outcome::Allowed,
            detail,
        );
        Ok(id)
    })
}

async fn connected(to: &str, target: Target) -> Result<Stream, CallFailed> {
    let made = tokio::time::timeout(DIALS, connect(target)).await;
    let made = made.map_err(|_| {
        let within = DIALS.as_secs();
        refused(format!("no answer from {to} within {within} s"))
    })?;
    made.map_err(|why| refused(format!("could not connect to {to}: {why}")))
}

/// Close the connection `id`, if it is still there.
fn end(host: &Host, client: u32, id: u64, why: &str) {
    host.with(|server, _| {
        let held = server.forwards.clients.get(&client);
        let open = held.and_then(|held| held.open.borrow_mut().remove(&id));
        if let Some(open) = open {
            closed(server.clients.get(&client), id, &open, why);
        }
    });
}

fn closed(by: Option<&Client>, id: u64, open: &Open, why: &str) {
    open.over.cancel();
    let detail = json!({
        "client": by.map(|one| one.id),
        "forward": id,
        "sent": open.sent.get(),
        "received": open.received.get(),
        "reason": why,
    });
    record(
        by,
        Kind::ForwardClose,
        wire::CLOSE,
        &open.to,
        Outcome::Allowed,
        detail,
    );
}

/// Keep a record of who reached what, and never of what was said there.
fn record(
    by: Option<&Client>,
    kind: Kind,
    method: &str,
    to: &str,
    outcome: Outcome,
    detail: serde_json::Value,
) {
    if audit::enabled() {
        audit::emit(
            kind,
            actor(by),
            method,
            Some(to.to_owned()),
            outcome,
            detail,
        );
    }
}

impl Server {
    /// What `client` has. One that left gets nothing: nobody would end it.
    fn held(&mut self, client: u32) -> Option<Rc<Held>> {
        self.clients.get(&client)?;
        let held = self.forwards.clients.entry(client);
        Some(held.or_insert_with(|| Rc::new(Held::new())).clone())
    }

    /// Whether `client` is the owner, or on the device of `other`.
    fn is_same_or_owner(&self, client: u32, other: u32) -> bool {
        let who = |id| self.clients.get(&id).map(|one| &one.caller.actor.principal);
        who(client).is_some_and(|me| *me == PrincipalId::Owner || Some(me) == who(other))
    }

    /// Give a connection to `client`, and close it when nobody uses it.
    fn keep_open(&mut self, host: &Host, client: u32, open: Open) -> Option<u64> {
        let held = self.held(client)?;
        self.forwards.last += 1;
        let id = self.forwards.last;
        let open = Rc::new(open);
        held.open.borrow_mut().insert(id, open.clone());
        let host = host.clone();
        tokio::task::spawn_local(async move {
            if open
                .over
                .run_until_cancelled(open.is_left())
                .await
                .is_some()
            {
                end(&host, client, id, "idle");
            }
        });
        Some(id)
    }

    /// `client` is about to be gone, and so is all it forwarded.
    pub(super) fn forward_no_more(&mut self, client: u32) {
        self.end_listeners_of(client);
        let Some(held) = self.forwards.clients.remove(&client) else {
            return;
        };
        for (id, open) in held.open.take() {
            closed(self.clients.get(&client), id, &open, "disconnected");
        }
    }
}

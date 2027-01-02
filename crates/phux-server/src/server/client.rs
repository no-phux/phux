//! One connected client, and what waits to be written to it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use bytes::{Bytes, BytesMut};
use phux_core::actor::PrincipalKind;
use phux_core::block::{BlockKey, Caller};
use phux_protocol::ids::StreamId;
use phux_protocol::v2::server::{Detached, EventSent, ToClient};
use phux_protocol::v2::{self as wire, Change, Open};
use phux_protocol::wire::frame::DetachReason;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;

use super::rights::Rights;
use super::shown::Drawn;
use super::typed_on::Typing;
use crate::audit::AuditActor;
use crate::auth::Link;
use crate::edge::Viewer;
use crate::policy::{Revocation, WatchedConnection};
pub(super) use written::Written;

mod written;

/// Bytes that may wait for a client before its views stop following. They go
/// on from a new picture once it has read them. An estimate, not measured.
/// Little in tests, which put a client behind thousands of times.
pub(super) const BEHIND_BYTES: usize = if cfg!(test) { 16 * 1024 } else { 1024 * 1024 };

/// Bytes that may wait before it is given up. One picture of the longest
/// history sent fits several times. An estimate too.
const MOST_BYTES: usize = 32 * 1024 * 1024;

/// Room for a message to begin with. Most need no more, and one that does
/// gets it.
const SMALL: usize = 64;

/// A client.
#[derive(Debug)]
pub(super) struct Client {
    pub(super) id: u32,
    pub(super) name: String,
    pub(super) platform: Option<String>,
    /// What the person at it can do there.
    pub(super) features: Vec<String>,
    /// What it may see and do.
    pub(super) rights: Rights,
    /// The record that says so, when one does. It may be taken back.
    pub(super) proof: Option<WatchedConnection>,
    /// The browser link it came with.
    pub(super) link: Option<Link>,
    /// It is a part of this server, and nobody who is there.
    pub(super) is_own: bool,
    /// How many methods it waits for.
    pub(super) calls: usize,
    /// How many of them only wait for news.
    pub(super) listens: usize,
    /// Who it is, for what it does.
    pub(super) caller: Caller,
    /// Its program was started in a block here or by a creator, and is in none now.
    pub(super) has_left: bool,
    /// The same for the audit log.
    pub(super) actor: AuditActor,
    /// Whether a person is at it, which decides who takes a lease from whom.
    pub(super) kind: PrincipalKind,
    /// Most bytes in one piece of a picture.
    pub(super) chunk: usize,
    pub(super) wants: wire::Subscription,
    /// What it said last that it draws.
    pub(super) shown: Drawn,
    /// How many views it has opened.
    pub(super) streams: u64,
    pub(super) out: Out,
    /// What it typed, for when it comes back on another connection.
    pub(super) typing: Typing,
    /// Ends what is still looked up for it once it is gone.
    pub(super) gone: CancellationToken,
}

/// The way to a client's writer.
#[derive(Debug, Clone)]
pub(super) struct Out {
    send: mpsc::UnboundedSender<Queued>,
    queued: Rc<Cell<u64>>,
    waits: Rc<Cell<usize>>,
    /// So much of that is of pictures.
    pictures: Rc<Cell<usize>>,
    /// And so much is carried for its forwards.
    carried: Rc<Cell<usize>>,
    /// How much waits for each view besides pictures.
    views: Rc<RefCell<Waiting>>,
    /// The block that each view shows.
    shown: Rc<RefCell<BTreeMap<StreamId, wire::BlockKey>>>,
    /// The view that was typed into last.
    typed: Rc<Cell<Option<StreamId>>>,
    /// It is to be let go.
    over: Rc<Notify>,
    /// Nothing that waits is for it any more, but the last.
    is_cut: Rc<Cell<bool>>,
    /// Nothing more is said once what waits is written.
    last: Rc<Cell<bool>>,
    /// Nothing more is taken from it.
    closed: CancellationToken,
}

#[derive(Debug)]
struct Queued {
    /// How many were queued before it.
    nth: u64,
    frame: Bytes,
    about: About,
    turn: Turn,
}

/// Bytes that wait for each view that has some. Those are few, and this is
/// asked for each message to each client.
#[derive(Debug, Default)]
struct Waiting(Vec<(StreamId, usize)>);

impl Waiting {
    fn of(&self, view: StreamId) -> usize {
        let its = self.0.iter().find(|(of, _)| *of == view);
        its.map_or(0, |(_, bytes)| *bytes)
    }

    fn add(&mut self, view: StreamId, bytes: usize) {
        match self.0.iter_mut().find(|(of, _)| *of == view) {
            Some((_, waits)) => *waits += bytes,
            None => self.0.push((view, bytes)),
        }
    }

    fn take(&mut self, view: StreamId, bytes: usize) {
        let Some(at) = self.0.iter().position(|(of, _)| *of == view) else {
            return;
        };
        let left = self.0[at].1.saturating_sub(bytes);
        if left > 0 {
            self.0[at].1 = left;
        } else {
            self.0.swap_remove(at);
        }
    }
}

/// What a message is about. It stays in order with all else about that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum About {
    /// It is for this view, of this block.
    View(StreamId, wire::BlockKey),
    /// It tells how this block is, whatever its views show.
    Block(wire::BlockKey),
    /// Perhaps any view, such as an answer or a change of the tree.
    Any,
    /// The connection alone, and so nothing that a view shows. A client asks
    /// how it is while somebody types, and the letters would wait for the answer.
    Link,
}

impl About {
    const fn view(self) -> Option<StreamId> {
        match self {
            Self::View(view, _) => Some(view),
            Self::Block(_) | Self::Any | Self::Link => None,
        }
    }

    /// Whether the other keeps its place before or behind it.
    fn goes_with(self, other: Self) -> bool {
        match (self, other) {
            (Self::View(one, _), Self::View(other, _)) => one == other,
            (Self::View(_, shown), Self::Block(block))
            | (Self::Block(block), Self::View(_, shown)) => shown == block,
            (Self::View(..), Self::Link) | (Self::Link, Self::View(..)) => false,
            _ => true,
        }
    }
}

/// What a message waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    /// Nothing.
    Soon,
    /// It is part of a picture, which everything of another view overtakes.
    Picture,
    /// Everything else, for it is a piece of what a forward carries.
    Last,
}

impl Out {
    pub(super) fn new() -> (Self, Written) {
        let (send, recv) = mpsc::unbounded_channel();
        let out = Self {
            send,
            queued: Rc::default(),
            waits: Rc::default(),
            pictures: Rc::default(),
            carried: Rc::default(),
            views: Rc::default(),
            shown: Rc::default(),
            typed: Rc::default(),
            over: Rc::new(Notify::new()),
            is_cut: Rc::default(),
            last: Rc::default(),
            closed: CancellationToken::new(),
        };
        let written = Written::new(recv, &out);
        (out, written)
    }

    /// Queue a message.
    pub(super) fn say(&self, message: impl Into<ToClient>) {
        self.queue(&message.into(), Turn::Soon);
    }

    /// Queue a part of a picture.
    pub(super) fn say_picture(&self, message: impl Into<ToClient>) {
        self.queue(&message.into(), Turn::Picture);
    }

    /// Queue a piece of what a forward carries, which holds up nothing else.
    pub(super) fn say_last(&self, message: impl Into<ToClient>) {
        self.queue(&message.into(), Turn::Last);
    }

    fn queue(&self, message: &ToClient, turn: Turn) {
        if self.is_cut.get() {
            return;
        }
        let mut frame = BytesMut::with_capacity(SMALL);
        if let Err(fault) = message.encode(&mut frame) {
            // It would wait for this forever, or go on without it.
            tracing::error!(%fault, what = message.spec().name, "a message can't be written");
            self.over.notify_one();
            return;
        }
        self.waits.set(self.waits.get() + frame.len());
        let about = self.about(message);
        match turn {
            Turn::Soon => {
                if let Some(view) = about.view() {
                    self.views.borrow_mut().add(view, frame.len());
                }
            }
            Turn::Picture => self.pictures.set(self.pictures.get() + frame.len()),
            Turn::Last => self.carried.set(self.carried.get() + frame.len()),
        }
        if self.waits.get() > MOST_BYTES {
            tracing::warn!("a client does not read what it is sent");
            self.over.notify_one();
            return;
        }
        self.send(frame.freeze(), about, turn);
    }

    fn send(&self, frame: Bytes, about: About, turn: Turn) {
        let nth = self.queued.get();
        self.queued.set(nth + 1);
        // One that is gone needs nothing.
        drop(self.send.send(Queued {
            nth,
            frame,
            about,
            turn,
        }));
    }

    /// Someone wants the client to leave. It is told so, and then given up.
    pub(super) fn dismiss(&self) {
        self.say_why(
            DetachReason::Requested,
            "another client asked this one to leave",
        );
        self.over.notify_one();
    }

    /// Its record gives it nothing any more. Of all that waits it hears only
    /// this, and nothing after it.
    pub(super) fn cut(&self, why: Revocation) {
        self.say_why(why.detach_reason(), why.message());
        self.is_cut.set(true);
        self.over.notify_one();
    }

    /// The server ends. The client is told so, and nothing after it.
    pub(super) fn part(&self, why: DetachReason) {
        self.say_why(why, why.describe());
        self.finish();
    }

    /// It is on another connection by now, and nobody reads this one.
    pub(super) fn ends(&self) {
        self.over.notify_one();
    }

    fn say_why(&self, reason: DetachReason, message: &str) {
        self.say(Detached {
            reason: Some(reason as u8),
            message: Some(message.to_owned()),
        });
    }

    /// This is the last it hears, once all of that is written. It is still
    /// heard itself.
    pub(super) fn finish(&self) {
        self.last.set(true);
        // Wakes the writer.
        self.send(Bytes::new(), About::Any, Turn::Soon);
    }

    /// What it sent already is the last that is heard of it.
    pub(super) fn close(&self) {
        self.closed.cancel();
    }

    /// Until [`Self::close`].
    pub(super) async fn is_closed(&self) {
        self.closed.cancelled().await;
    }

    /// This view shows this block, until it is told that it ended.
    pub(super) fn shows(&self, view: StreamId, block: BlockKey) {
        let block = wire::BlockKey::from_bytes(*block.as_bytes());
        self.shown.borrow_mut().insert(view, block);
    }

    /// Someone types into this view, so what it shows goes first from now on.
    pub(super) fn types_into(&self, view: StreamId) {
        self.typed.set(Some(view));
    }

    /// Whether so much waits that another picture has to wait too. So at most
    /// one large one is held for a client that does not read.
    pub(super) fn is_full(&self) -> bool {
        self.waits.get() - self.carried.get() > BEHIND_BYTES
    }

    /// Whether some of a picture waits. The next one waits for that, so a key
    /// is never behind more than one.
    pub(super) fn has_picture(&self) -> bool {
        self.pictures.get() > 0
    }

    /// Whether this view stops following. A picture may be larger than what
    /// waits otherwise, and would put a view behind by itself: that would get
    /// a new one each time, for as long as the program says anything. A view
    /// that has little waiting goes on when the others stop, and the one typed
    /// into with as much as they all had, until twice that waits.
    pub(super) fn is_behind(&self, view: StreamId) -> bool {
        let all = self.waits.get() - self.pictures.get() - self.carried.get();
        if all <= BEHIND_BYTES {
            return false;
        }
        let its = self.views.borrow().of(view);
        let is_typed = self.typed.get() == Some(view);
        let room = if is_typed {
            BEHIND_BYTES
        } else {
            BEHIND_BYTES / 16
        };
        all > 2 * BEHIND_BYTES || its > room
    }

    fn about(&self, message: &ToClient) -> About {
        let view = match message {
            ToClient::CutBegin(it) => it.stream,
            ToClient::CutChunk(it) => it.stream,
            ToClient::CutReady(it) => it.stream,
            ToClient::Output(it) => it.stream,
            ToClient::LogRecord(it) => it.stream,
            ToClient::LogGap(it) => it.stream,
            ToClient::ViewDown(it) => it.stream,
            ToClient::ViewEnd(it) => it.stream,
            ToClient::Pong(_) => return About::Link,
            ToClient::EventSent(it) => match &it.event.change {
                // These come often, and most from what puts out a lot.
                Open::Known(
                    Change::Status { block, .. }
                    | Change::Unseen { block, .. }
                    | Change::Finished { block, .. }
                    | Change::Custom { block, .. },
                ) => return About::Block(*block),
                _ => return About::Any,
            },
            _ => return About::Any,
        };
        let mut shown = self.shown.borrow_mut();
        let block = match message {
            ToClient::ViewEnd(_) => shown.remove(&view),
            _ => shown.get(&view).copied(),
        };
        block.map_or(About::Any, |block| About::View(view, block))
    }

    /// Until the server gives the client up.
    pub(super) async fn is_over(&self) {
        self.over.notified().await;
    }
}

impl Client {
    /// What it can see.
    pub(super) fn viewer(&self) -> Viewer<'_> {
        self.rights.viewer()
    }

    pub(super) fn reference(&self) -> wire::ClientRef {
        wire::ClientRef {
            id: self.id,
            name: self.name.clone(),
        }
    }

    pub(super) const fn listens(&self) -> bool {
        self.wants.host || self.wants.every_session || !self.wants.sessions.is_empty()
    }

    /// Pass on what it asked to hear of.
    pub(super) fn tell(&self, events: Vec<EventSent>) {
        for event in events {
            let wanted = event.session.map_or(self.wants.host, |session| {
                let on = wire::SessionOn {
                    host: event.host,
                    session,
                };
                self.wants.every_session || self.wants.sessions.contains(&on)
            });
            if wanted {
                self.out.say(event);
            }
        }
    }
}

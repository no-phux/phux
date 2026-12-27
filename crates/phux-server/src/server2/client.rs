//! One connected client, and what waits to be written to it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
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
use crate::audit::AuditActor;
use crate::auth::Link;
use crate::edge2::Viewer;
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
    /// How many methods it waits for.
    pub(super) calls: usize,
    /// How many of them only wait for news.
    pub(super) listens: usize,
    /// Who it is, for what it does.
    pub(super) caller: Caller,
    /// Its program was started in a block here, and is in none now.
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
    views: Rc<RefCell<HashMap<StreamId, usize>>>,
    /// What was typed into last.
    typed: Rc<Cell<Option<Typed>>>,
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

/// A view that is typed into, and the block that it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Typed {
    view: StreamId,
    block: wire::BlockKey,
}

/// What a message is about. It stays in order with all else about that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum About {
    /// It is for this view.
    View(StreamId),
    /// It tells how this block is, whatever its views show.
    Block(wire::BlockKey),
    /// Perhaps any view, such as an answer or a change of the tree.
    Any,
}

impl About {
    const fn view(self) -> Option<StreamId> {
        match self {
            Self::View(view) => Some(view),
            Self::Block(_) | Self::Any => None,
        }
    }

    /// Whether what is typed into has to stay behind that.
    fn holds(self, typed: Typed) -> bool {
        match self {
            Self::View(view) => view == typed.view,
            Self::Block(block) => block == typed.block,
            Self::Any => true,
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
        let mut frame = BytesMut::new();
        if let Err(fault) = message.encode(&mut frame) {
            // It would wait for this forever, or go on without it.
            tracing::error!(%fault, what = message.spec().name, "a message can't be written");
            self.over.notify_one();
            return;
        }
        self.waits.set(self.waits.get() + frame.len());
        let about = about(message);
        match turn {
            Turn::Soon => {
                if let Some(view) = about.view() {
                    *self.views.borrow_mut().entry(view).or_default() += frame.len();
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

    /// Someone types into this view, so what it shows goes first from now on.
    pub(super) fn types_into(&self, view: StreamId, block: BlockKey) {
        let block = wire::BlockKey::from_bytes(*block.as_bytes());
        self.typed.set(Some(Typed { view, block }));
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
        let its = self.views.borrow().get(&view).copied().unwrap_or(0);
        let is_typed = self.typed.get().is_some_and(|typed| typed.view == view);
        let room = if is_typed {
            BEHIND_BYTES
        } else {
            BEHIND_BYTES / 16
        };
        all > 2 * BEHIND_BYTES || (all > BEHIND_BYTES && its > room)
    }

    /// Until the server gives the client up.
    pub(super) async fn is_over(&self) {
        self.over.notified().await;
    }
}

fn about(message: &ToClient) -> About {
    match message {
        ToClient::CutBegin(it) => About::View(it.stream),
        ToClient::CutChunk(it) => About::View(it.stream),
        ToClient::CutReady(it) => About::View(it.stream),
        ToClient::Output(it) => About::View(it.stream),
        ToClient::LogRecord(it) => About::View(it.stream),
        ToClient::LogGap(it) => About::View(it.stream),
        ToClient::ViewDown(it) => About::View(it.stream),
        ToClient::ViewEnd(it) => About::View(it.stream),
        ToClient::EventSent(it) => match &it.event.change {
            // These come often, and most from what puts out a lot.
            Open::Known(
                Change::Status { block, .. }
                | Change::Unseen { block, .. }
                | Change::Finished { block, .. }
                | Change::Custom { block, .. },
            ) => About::Block(*block),
            _ => About::Any,
        },
        _ => About::Any,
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

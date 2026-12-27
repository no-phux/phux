//! One connected client, and what waits to be written to it.

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;

use bytes::{Bytes, BytesMut};
use phux_core::actor::PrincipalKind;
use phux_core::block::Caller;
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::{Detached, EventSent, ToClient};
use phux_protocol::wire::frame::DetachReason;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;

use super::rights::Rights;
use super::shown::Drawn;
use crate::audit::AuditActor;
use crate::edge2::Viewer;
use crate::policy::{Revocation, WatchedConnection};

/// Bytes that may wait for a client before its views stop following. They go
/// on from a new picture once it has read them. An estimate, not measured.
/// Little in tests, which put a client behind thousands of times.
pub(super) const BEHIND_BYTES: usize = if cfg!(test) { 16 * 1024 } else { 1024 * 1024 };

/// Bytes that may wait before it is given up. One picture of the longest
/// history sent fits several times. An estimate too.
const MOST_BYTES: usize = 32 * 1024 * 1024;

/// Most bytes written at once, so that many small messages are one write. A
/// part of a picture comes on top.
const WRITE_BYTES: usize = 64 * 1024;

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
    waits: Rc<Cell<usize>>,
    /// So much of that is of pictures.
    pictures: Rc<Cell<usize>>,
    /// And so much is carried for its forwards.
    carried: Rc<Cell<usize>>,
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
    frame: Bytes,
    /// The view it is for.
    stream: Option<StreamId>,
    turn: Turn,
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

/// The writer's end.
#[derive(Debug)]
pub(super) struct Written {
    recv: mpsc::UnboundedReceiver<Queued>,
    /// What goes first.
    soon: VecDeque<Queued>,
    /// Pictures, and what comes after one in its view. Everything else
    /// overtakes them: a large picture in one view holds up no key in another.
    /// The views take turns, so nor does it hold up a small picture there and
    /// the keys behind that.
    later: VecDeque<VecDeque<Queued>>,
    /// What forwards carry, one piece at a time behind all that.
    last_of_all: VecDeque<Queued>,
    waits: Rc<Cell<usize>>,
    pictures: Rc<Cell<usize>>,
    carried: Rc<Cell<usize>>,
    last: Rc<Cell<bool>>,
    is_cut: Rc<Cell<bool>>,
    /// Bytes of pictures that were taken and not written yet.
    taken: usize,
    /// The same of what forwards carry.
    taken_last: usize,
    /// Where each message of the last batch ends in it.
    ends: Vec<usize>,
}

impl Out {
    pub(super) fn new() -> (Self, Written) {
        let (send, recv) = mpsc::unbounded_channel();
        let waits = Rc::new(Cell::new(0));
        let pictures = Rc::new(Cell::new(0));
        let carried = Rc::new(Cell::new(0));
        let last = Rc::new(Cell::new(false));
        let out = Self {
            send,
            waits: waits.clone(),
            pictures: pictures.clone(),
            carried: carried.clone(),
            over: Rc::new(Notify::new()),
            is_cut: Rc::default(),
            last: last.clone(),
            closed: CancellationToken::new(),
        };
        let written = Written {
            recv,
            soon: VecDeque::new(),
            later: VecDeque::new(),
            last_of_all: VecDeque::new(),
            waits,
            pictures,
            carried,
            last,
            is_cut: out.is_cut.clone(),
            taken: 0,
            taken_last: 0,
            ends: Vec::new(),
        };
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
        match turn {
            Turn::Soon => {}
            Turn::Picture => self.pictures.set(self.pictures.get() + frame.len()),
            Turn::Last => self.carried.set(self.carried.get() + frame.len()),
        }
        if self.waits.get() > MOST_BYTES {
            tracing::warn!("a client does not read what it is sent");
            self.over.notify_one();
            return;
        }
        // One that is gone needs nothing.
        drop(self.send.send(Queued {
            frame: frame.freeze(),
            stream: stream_of(message),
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
        drop(self.send.send(Queued {
            frame: Bytes::new(),
            stream: None,
            turn: Turn::Soon,
        }));
    }

    /// What it sent already is the last that is heard of it.
    pub(super) fn close(&self) {
        self.closed.cancel();
    }

    /// Until [`Self::close`].
    pub(super) async fn is_closed(&self) {
        self.closed.cancelled().await;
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

    /// Whether its views stop following. A picture may be larger than what
    /// waits otherwise, and would put a view behind by itself: that would get
    /// a new one each time, for as long as the program says anything.
    pub(super) fn is_behind(&self) -> bool {
        self.waits.get() - self.pictures.get() - self.carried.get() > BEHIND_BYTES
    }

    /// Until the server gives the client up.
    pub(super) async fn is_over(&self) {
        self.over.notified().await;
    }
}

/// The view that a message has to stay in order with.
const fn stream_of(message: &ToClient) -> Option<StreamId> {
    match message {
        ToClient::CutBegin(it) => Some(it.stream),
        ToClient::CutChunk(it) => Some(it.stream),
        ToClient::CutReady(it) => Some(it.stream),
        ToClient::Output(it) => Some(it.stream),
        ToClient::LogRecord(it) => Some(it.stream),
        ToClient::LogGap(it) => Some(it.stream),
        ToClient::ViewDown(it) => Some(it.stream),
        ToClient::ViewEnd(it) => Some(it.stream),
        _ => None,
    }
}

impl Written {
    /// Put what to write next into `batch`, once there is something. `false`
    /// when nothing more comes.
    pub(super) async fn fill(&mut self, batch: &mut BytesMut) -> bool {
        if self.soon.is_empty() && self.later.is_empty() && self.last_of_all.is_empty() {
            let next = if self.last.get() {
                self.recv.try_recv().ok()
            } else {
                self.recv.recv().await
            };
            match next {
                Some(first) => self.sort(first),
                None => return false,
            }
        }
        self.pull(batch)
    }

    /// The same for what is there now. `false` when nothing is.
    pub(super) fn pull(&mut self, batch: &mut BytesMut) -> bool {
        let had = batch.len();
        self.ends.clear();
        while let Ok(more) = self.recv.try_recv() {
            self.sort(more);
        }
        if self.is_cut.get() {
            self.later.clear();
            self.last_of_all.clear();
            let last = self.soon.len().saturating_sub(1);
            self.soon.drain(..last);
        }
        while batch.len() < WRITE_BYTES {
            let Some(next) = self.soon.pop_front() else {
                break;
            };
            batch.extend_from_slice(&next.frame);
            self.ends.push(batch.len());
        }
        // One at least each time, or a busy view would keep it back forever.
        let is_next = |view: &VecDeque<Queued>| {
            let stream = view.front().and_then(|next| next.stream);
            !self.soon.iter().any(|held| held.stream == stream)
        };
        let next = self.later.iter().position(is_next);
        if let Some(mut view) = next.and_then(|at| self.later.remove(at)) {
            while let Some(next) = view.pop_front() {
                batch.extend_from_slice(&next.frame);
                self.ends.push(batch.len());
                if next.turn == Turn::Picture {
                    self.taken += next.frame.len();
                    break;
                }
            }
            if !view.is_empty() {
                self.later.push_back(view);
            }
        }
        if let Some(piece) = self.last_of_all.pop_front() {
            batch.extend_from_slice(&piece.frame);
            self.ends.push(batch.len());
            self.taken_last += piece.frame.len();
        }
        batch.len() > had
    }

    fn sort(&mut self, queued: Queued) {
        let is_its = |view: &&mut VecDeque<Queued>| {
            queued.stream.is_some() && view.front().map(|held| held.stream) == Some(queued.stream)
        };
        if queued.turn == Turn::Last {
            self.last_of_all.push_back(queued);
            return;
        }
        match self.later.iter_mut().find(is_its) {
            Some(view) => view.push_back(queued),
            None if queued.turn == Turn::Picture => self.later.push_back(VecDeque::from([queued])),
            None => self.soon.push_back(queued),
        }
    }

    /// Where each message of the last batch ends in it.
    pub(super) fn ends(&self) -> &[usize] {
        &self.ends
    }

    /// So much was written. Whether so little waits now that views can go on.
    pub(super) fn wrote(&mut self, bytes: usize) -> bool {
        let taken = std::mem::take(&mut self.taken);
        self.pictures.set(self.pictures.get().saturating_sub(taken));
        self.waits.set(self.waits.get().saturating_sub(bytes));
        let taken = std::mem::take(&mut self.taken_last);
        self.carried.set(self.carried.get().saturating_sub(taken));
        self.waits.get() - self.carried.get() < BEHIND_BYTES / 4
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

#[cfg(test)]
mod tests {
    use bytes::{Bytes, BytesMut};
    use phux_protocol::v2::Opaque;
    use phux_protocol::v2::server::{BlockResult, ToClient};
    use phux_protocol::wire::framing::split_frame;

    use super::{BEHIND_BYTES, Out};

    fn piece(request_id: u32, bytes: usize) -> BlockResult {
        BlockResult {
            request_id,
            result: Opaque::new("a/1", vec![0; bytes]),
            operation: None,
        }
    }

    fn numbers(batch: &mut BytesMut) -> Vec<u32> {
        let mut numbers = Vec::new();
        while let Ok(Some(frame)) = split_frame(batch) {
            let frame: Bytes = frame.freeze();
            let message = phux_protocol::v2::FromServer::decode(&frame);
            if let Ok(phux_protocol::v2::FromServer::Client(ToClient::BlockResult(one))) = message {
                numbers.push(one.request_id);
            }
        }
        numbers
    }

    /// So a key waits for one piece at most, and no view stops because of a copy.
    #[test]
    fn what_a_forward_carries_waits_for_all_else() {
        let (out, mut written) = Out::new();
        for number in 1..=3 {
            out.say_last(piece(number, BEHIND_BYTES));
        }
        out.say(piece(10, 1));
        assert!(!out.is_behind() && !out.is_full());
        let mut batch = BytesMut::new();
        assert!(written.pull(&mut batch));
        let first = batch.len();
        assert_eq!(numbers(&mut batch), [10, 1]);
        assert!(written.wrote(first));
        out.say(piece(11, 1));
        assert!(written.pull(&mut batch));
        assert_eq!(numbers(&mut batch), [11, 2]);
    }
}

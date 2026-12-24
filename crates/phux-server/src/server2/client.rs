//! One connected client, and what waits to be written to it.

use std::cell::Cell;
use std::rc::Rc;

use bytes::{Bytes, BytesMut};
use phux_core::actor::PrincipalKind;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::{EventSent, ToClient};
use tokio::sync::{Notify, mpsc};

use crate::edge2::Viewer;

/// Bytes that may wait for a client before its views stop following. They go
/// on from a new picture once it has read them. An estimate, not measured.
pub(super) const BEHIND_BYTES: usize = 1024 * 1024;

/// Bytes that may wait before it is given up. One picture of the longest
/// history sent fits several times. An estimate too.
const MOST_BYTES: usize = 32 * 1024 * 1024;

/// A client.
#[derive(Debug)]
pub(super) struct Client {
    pub(super) id: u32,
    pub(super) name: String,
    pub(super) platform: Option<String>,
    pub(super) sees: Viewer<'static>,
    /// Whether a person is at it, which decides who takes a lease from whom.
    pub(super) kind: PrincipalKind,
    /// Most bytes in one piece of a picture.
    pub(super) chunk: usize,
    pub(super) wants: wire::Subscription,
    /// How many views it has opened.
    pub(super) streams: u64,
    pub(super) out: Out,
}

/// The way to a client's writer.
#[derive(Debug, Clone)]
pub(super) struct Out {
    send: mpsc::UnboundedSender<Bytes>,
    waits: Rc<Cell<usize>>,
    /// It is to be let go.
    over: Rc<Notify>,
}

/// The writer's end.
#[derive(Debug)]
pub(super) struct Written {
    recv: mpsc::UnboundedReceiver<Bytes>,
    waits: Rc<Cell<usize>>,
}

impl Out {
    pub(super) fn new() -> (Self, Written) {
        let (send, recv) = mpsc::unbounded_channel();
        let waits = Rc::new(Cell::new(0));
        let out = Self {
            send,
            waits: waits.clone(),
            over: Rc::new(Notify::new()),
        };
        (out, Written { recv, waits })
    }

    /// Queue a message.
    pub(super) fn say(&self, message: impl Into<ToClient>) {
        let message = message.into();
        let mut frame = BytesMut::new();
        if let Err(fault) = message.encode(&mut frame) {
            // It would wait for this forever, or go on without it.
            tracing::error!(%fault, what = message.spec().name, "a message can't be written");
            self.over.notify_one();
            return;
        }
        self.waits.set(self.waits.get() + frame.len());
        if self.waits.get() > MOST_BYTES {
            tracing::warn!("a client does not read what it is sent");
            self.over.notify_one();
            return;
        }
        // One that is gone needs nothing.
        drop(self.send.send(frame.freeze()));
    }

    pub(super) fn waits(&self) -> usize {
        self.waits.get()
    }

    /// Until the server gives the client up.
    pub(super) async fn is_over(&self) {
        self.over.notified().await;
    }
}

impl Written {
    pub(super) async fn next(&mut self) -> Option<Bytes> {
        self.recv.recv().await
    }

    pub(super) fn try_next(&mut self) -> Option<Bytes> {
        self.recv.try_recv().ok()
    }

    /// So much was written. Whether so little waits now that views can go on.
    pub(super) fn wrote(&self, bytes: usize) -> bool {
        self.waits.set(self.waits.get().saturating_sub(bytes));
        self.waits.get() < BEHIND_BYTES / 4
    }
}

impl Client {
    /// What it can see.
    pub(super) const fn viewer(&self) -> Viewer<'_> {
        self.sees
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

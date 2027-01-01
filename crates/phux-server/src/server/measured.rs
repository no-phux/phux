//! What one message to the server costs, without sockets around it.
//!
//! Each step is the production code: a client's frame is decoded and heard,
//! what that woke has its turn, and what is said is taken from each client's
//! queue as its writer takes it. All of it is on one thread and nothing waits
//! for a clock, so the same message costs the same instructions every time but
//! for the keys, which are random. The `icount` bench counts them.

use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Wake, Waker};

use bytes::{Bytes, BytesMut};
use phux_core::block::Model;
use phux_core::{FreshKeys as _, InstanceId};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Hello;
use phux_resource::creator::Creator;
use tokio::task::LocalSet;

use super::client::{Out, Written};
use super::handover::Door;
use super::host::{Host, owner};
use super::keep::Stored;
use super::listeners::Who;
use super::rest::Rest;
use super::settings::{Current, Settings};
use crate::audit::AuditActor;
use crate::creators::Registry;
use crate::policy::ConnectionGrant;
use crate::policy::testing::{parse_scopes, scoped_grant};
use crate::state::{OsKeys, now_stamp};

type Failure = Box<dyn std::error::Error>;

/// A server with nobody in it, whose store is in `dir`.
pub(super) fn a_host(dir: &Path) -> Result<Host, Failure> {
    let opened = super::opening::open_or_make(&dir.join("store"), false, now_stamp())?;
    let stored = Stored::new(opened.store, opened.journal_seq);
    let server = InstanceId::from_bytes(OsKeys.fresh());
    let rest = Rest::new(InstanceId::from_bytes([7; 16]));
    let registry = Registry::new(opened.model, stored, rest, server, Box::new(OsKeys));
    Ok(Host::new(
        registry.map_err(|why| why.to_string())?,
        server,
        "test".to_owned(),
        Current::new(Settings::fixed(&phux_config::Config::default())),
        Vec::new(),
        super::JUDGES_WITHIN,
        Door::new(None).0,
    ))
}

/// A server, and who is connected to it.
#[derive(Debug)]
pub struct Room {
    host: Host,
    seats: Vec<Seat>,
    // Last: what the server started runs on it.
    tasks: LocalSet,
    runtime: tokio::runtime::Runtime,
}

#[derive(Debug)]
struct Seat {
    id: u32,
    written: Written,
    bytes: BytesMut,
}

/// Whether something was woken since it was asked last.
#[derive(Debug, Default)]
struct Woken(AtomicBool);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Room {
    /// A server that keeps its records in `dir` and has one creator.
    ///
    /// # Errors
    ///
    /// When the records can't be made, or a runtime.
    pub fn new(dir: &Path, creator: Arc<dyn Creator>) -> Result<Self, Failure> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let mut room = Self {
            host: a_host(dir)?,
            seats: Vec::new(),
            tasks: LocalSet::new(),
            runtime,
        };
        {
            let _on = (room.runtime.enter(), room.tasks.enter());
            drop(super::hold(&room.host, creator, None));
        }
        room.run();
        Ok(room)
    }

    /// Let someone in: the owner, or who has these scopes.
    ///
    /// # Errors
    ///
    /// When the scopes are no grant.
    pub fn join(&mut self, scopes: Option<&[&str]>) -> Result<usize, Failure> {
        let grant = match scopes {
            Some(scopes) => scoped_grant(&parse_scopes(scopes), None)?,
            None => ConnectionGrant::owner(),
        };
        let mut caller = owner();
        caller.actor.principal = grant.principal().clone();
        let (out, written) = Out::new();
        let hello = Hello::new("measured");
        let who = Who {
            grant,
            bearer: None,
            caller,
            has_left: false,
            actor: AuditActor::server(),
            link: None,
            is_own: false,
        };
        let id = self.host.with(|server, _| server.join(&hello, who, out));
        self.seats.push(Seat {
            id,
            written,
            bytes: BytesMut::new(),
        });
        Ok(self.seats.len() - 1)
    }

    /// Hear one frame from that client, and let everything it woke have its
    /// turn. What is no message of a client does nothing.
    pub fn hear(&self, seat: usize, frame: &Bytes) {
        let Ok(wire::ToServer::Client(message)) = wire::ToServer::decode(frame) else {
            return;
        };
        let id = self.seats[seat].id;
        {
            let _on = (self.runtime.enter(), self.tasks.enter());
            self.host.with(|server, now| server.hear(id, message, now));
        }
    }

    /// Give every task its turn until all of them wait.
    pub fn run(&mut self) {
        let _on = self.runtime.enter();
        let woken = Arc::new(Woken(AtomicBool::new(true)));
        let waker = Waker::from(woken.clone());
        let mut context = Context::from_waker(&waker);
        while woken.0.swap(false, Ordering::Relaxed) {
            let _ = Future::poll(Pin::new(&mut self.tasks), &mut context);
        }
    }

    /// Write to this client's socket what is there for it, a piece at a time.
    pub fn write(&mut self, seat: usize, mut to: impl FnMut(&[u8])) {
        let Seat { id, written, bytes } = &mut self.seats[seat];
        while written.pull(bytes) {
            to(bytes);
            if written.wrote(bytes.len()) {
                self.host.with(|server, _| server.caught_up(*id));
            }
            bytes.clear();
        }
    }

    /// Look at the records.
    pub fn look<R>(&self, at: impl FnOnce(&Model) -> R) -> R {
        self.host.with(|server, _| at(&server.known))
    }
}

//! Local port forwards through one phux connection, like `ssh -L`
//! (`docs/ssh.md#forwarding-a-port`): the one policy behind `phux forward -L`
//! and the loopback links clients open from another machine's panes.
//!
//! A [`LocalForwards`] listens here and carries each accepted connection to
//! a port the server dials with [`forward::open`] and [`forward::relay`].
//! Its listeners outlive a phux reconnect: a connection accepted while the
//! phux connection is down is closed, and the next one is served once it is
//! back. Dropping the manager stops every forward and closes everything it
//! carries.
//!
//! Nothing is dialed until a connection arrives: the server is never asked
//! to reach a port just to check it, since a sign-in's one-shot callback
//! server would take that as its one request. A refusal is reported from the
//! first connection it stops ([`Report`]).
//!
//! When the server keeps the forward registry (`FORWARD_REGISTRY`), each
//! listener is announced to it, so `phux forward ls` on any client lists it
//! and `phux forward close` stops it. A client feeds the manager its events
//! ([`LocalForwards::handle_event`]): a reconnect announces every listener
//! again, and a listener another client stopped closes here.

mod announce;
mod bind;
pub mod link;
pub mod open;
pub mod ports;

use std::fmt;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::task::Poll;
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::{AbortHandle, JoinSet};

use self::announce::Announced;
use self::bind::bind_loopback;
#[cfg(test)]
use self::bind::{Reuse, bind_both};
pub use self::link::LoopbackLink;
pub use self::open::Open;
use crate::control::Status;
use crate::control::forward::{self, ForwardError};
use crate::runtime::Client;

/// What a forward reaches: a host as the server dials it, and a port; or,
/// as the forward registry spells it, a Unix socket's absolute path as the
/// host with port 0 ([`Remote::unix`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Remote {
    /// `localhost`, `127.0.0.1`, `::1`, or a target the server's
    /// `[forward] allow` lists; or the Unix socket's path.
    pub host: String,
    /// The port there; 0 for a Unix socket.
    pub port: u16,
}

impl Remote {
    /// `port` on the server's loopback, both address families.
    #[must_use]
    pub fn loopback(port: u16) -> Self {
        Self {
            host: "localhost".to_owned(),
            port,
        }
    }

    /// The Unix socket at `path` on the server, which its `[forward] allow`
    /// must list (`FORWARD_OPEN_UNIX`).
    #[must_use]
    pub fn unix(path: impl Into<String>) -> Self {
        Self {
            host: path.into(),
            port: 0,
        }
    }

    /// The Unix socket's path, when it reaches one.
    #[must_use]
    pub fn unix_path(&self) -> Option<&str> {
        self.host.starts_with('/').then_some(self.host.as_str())
    }
}

impl fmt::Display for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&forward::target_label(&self.host, self.port))
    }
}

/// One running forward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forward {
    /// Where it listens here. A loopback forward also listens on `[::1]` at
    /// the same port when it can.
    pub local: SocketAddr,
    /// What it reaches on the server's machine.
    pub remote: Remote,
}

/// Which local port a loopback forward may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Port {
    /// The remote's own number when nothing here serves it, else another.
    Prefer,
    /// Only the remote's own number: a sign-in comes back to exactly it.
    Same,
}

/// Why [`LocalForwards::ensure`] started nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnsureError {
    /// Not connected, or the server does not serve `FORWARD_TCP`.
    #[error(transparent)]
    Forward(#[from] ForwardError),
    /// [`Port::Same`], and a program here already serves that port.
    #[error("port {0} is in use on this machine")]
    PortTaken(u16),
    /// Nothing here could listen.
    #[error("cannot listen on this machine: {0}")]
    Listen(String),
}

/// Where one carried connection failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The listener could not take a connection.
    Accept,
    /// The server would not dial the target.
    Open,
    /// The connection broke after it was carried.
    Relay,
}

/// A connection a forward could not carry, for whoever is watching.
///
/// A lost phux connection is not one: the client's own status says so. The
/// same failure again is reported once, until a connection is carried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The forward's target.
    pub remote: Remote,
    /// Where it failed.
    pub stage: Stage,
    /// Why.
    pub error: ForwardError,
}

/// Hears each [`Failure`], on the forwards' own thread.
pub type Report = Arc<dyn Fn(Failure) + Send + Sync>;

/// How long a forward waits after its listener fails to accept (out of file
/// descriptors, say) before trying again.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(250);

/// How long a stopped forward's listeners may take to close.
const STOP_DEADLINE: Duration = Duration::from_secs(2);

/// The forwards over one [`Client`], on a thread of their own.
pub struct LocalForwards {
    client: Client,
    report: Report,
    handle: tokio::runtime::Handle,
    running: Mutex<Vec<Running>>,
    /// The connection the events handed to [`Self::handle_event`] come
    /// from: a stop queued before a reconnect still names that connection's
    /// listener.
    event_epoch: std::sync::atomic::AtomicU64,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl fmt::Debug for LocalForwards {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalForwards")
            .field("forwards", &self.list())
            .finish_non_exhaustive()
    }
}

/// A forward and the task accepting for it; dropped, it stops, and its
/// listeners are closed by the time the drop returns.
struct Running {
    forward: Forward,
    carrier: Arc<Carrier>,
    accepting: AbortHandle,
    /// Disconnects once the task, and with it every listener, is gone.
    closed: mpsc::Receiver<()>,
    /// Its registration on the server.
    announced: Arc<Mutex<Announced>>,
    /// The forwards' runtime, where a registration still being answered is
    /// withdrawn once it is.
    handle: tokio::runtime::Handle,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.accepting.abort();
        // Wakes when the sender drops, which is after the listeners do.
        let _ = self.closed.recv_timeout(STOP_DEADLINE);
        announce::withdraw(&self.carrier.client, &self.handle, &self.announced);
    }
}

impl LocalForwards {
    /// Forwards over `client`, telling `report` about each connection one
    /// could not carry.
    ///
    /// # Errors
    /// The forwards' thread or its runtime could not start.
    pub fn new(client: Client, report: Report) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("phux-local-forward".to_owned())
            .spawn(move || {
                // Either a stop or the manager gone; both end every forward,
                // as the runtime drops their tasks on the way out.
                let _ = runtime.block_on(stopped);
            })?;
        let event_epoch = std::sync::atomic::AtomicU64::new(client.connection_epoch());
        Ok(Self {
            client,
            report,
            handle,
            running: Mutex::new(Vec::new()),
            event_epoch,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// Forward `port` on the server's loopback, and say where it listens
    /// here. A forward already running for it is reused. Otherwise the port
    /// is the same number when no program here serves it on either loopback
    /// (a sign-in that comes back to it, or a page that calls a fixed port,
    /// needs that); with [`Port::Prefer`] another one when one does.
    ///
    /// Callers are served one at a time, so two asking for one port at once
    /// share one forward.
    ///
    /// # Errors
    /// Not connected, no `FORWARD_TCP`, [`EnsureError::PortTaken`] for
    /// [`Port::Same`], or nothing here can listen.
    pub fn ensure(&self, port: u16, wanted: Port) -> Result<SocketAddr, EnsureError> {
        let remote = Remote::loopback(port);
        let mut running = self.lock();
        if let Some(found) = reusable(&running, &remote, wanted) {
            // Asked again: a failure it still meets is news again.
            found.carrier.forget_failure();
            return Ok(found.forward.local);
        }
        self.servable()?;
        let listeners = {
            let _runtime = self.handle.enter();
            bind_loopback(port, wanted)?
        };
        let started = self
            .start(listeners, remote)
            .map_err(|err| EnsureError::Listen(err.to_string()))?;
        let local = started.forward.local;
        self.announce(&started);
        running.push(started);
        drop(running);
        Ok(local)
    }

    /// Whether a connection carried now could be: connected, to a server
    /// that serves `FORWARD_TCP`.
    fn servable(&self) -> Result<(), ForwardError> {
        if self.client.status() != Status::Attached {
            return Err(ForwardError::NotConnected);
        }
        if !self
            .client
            .with_control(|control| control.forward_supported())
        {
            return Err(ForwardError::Unsupported);
        }
        Ok(())
    }

    /// Listen on `bind` and carry each connection to `remote`, as
    /// `phux forward -L` does: exactly that address, which may be taken.
    ///
    /// # Errors
    /// Nothing could listen there.
    pub fn listen(&self, bind: impl ToSocketAddrs, remote: Remote) -> io::Result<SocketAddr> {
        let listener = std::net::TcpListener::bind(bind)?;
        listener.set_nonblocking(true)?;
        let listener = {
            let _runtime = self.handle.enter();
            TcpListener::from_std(listener)?
        };
        let started = self.start(vec![listener], remote)?;
        let local = started.forward.local;
        self.announce(&started);
        self.lock().push(started);
        Ok(local)
    }

    /// Every running forward, oldest first.
    #[must_use]
    pub fn list(&self) -> Vec<Forward> {
        self.lock().iter().map(|r| r.forward.clone()).collect()
    }

    /// Stop the forward listening on `local`, closing what it carries; its
    /// port is free again when this returns. False when none listens there.
    pub fn close(&self, local: SocketAddr) -> bool {
        let mut running = self.lock();
        let Some(at) = running.iter().position(|r| r.forward.local == local) else {
            return false;
        };
        let stopped = running.remove(at);
        drop(running);
        drop(stopped);
        true
    }

    /// Stop every forward.
    pub fn close_all(&self) {
        let stopped = std::mem::take(&mut *self.lock());
        drop(stopped);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Accept on `listeners` for `remote`; the forward runs until the
    /// returned [`Running`] is dropped.
    fn start(&self, listeners: Vec<TcpListener>, remote: Remote) -> io::Result<Running> {
        let local = listeners
            .first()
            .ok_or_else(|| io::Error::from(io::ErrorKind::AddrNotAvailable))?
            .local_addr()?;
        let carrier = Arc::new(Carrier {
            client: self.client.clone(),
            remote: remote.clone(),
            report: Arc::clone(&self.report),
            said: Mutex::new(None),
        });
        let (closing, closed) = mpsc::channel();
        let accepting = Accepting {
            listeners,
            next: 0,
            _closing: closing,
        };
        let accepting = self
            .handle
            .spawn(Arc::clone(&carrier).accept(accepting))
            .abort_handle();
        Ok(Running {
            forward: Forward { local, remote },
            carrier,
            accepting,
            closed,
            announced: Arc::default(),
            handle: self.handle.clone(),
        })
    }
}

/// The running forward to `remote` a caller wanting `wanted` can use: one on
/// the remote's own number first, and with [`Port::Same`] only that. A
/// forward that got another number when the port was taken here stays, so a
/// page opened through it keeps working beside a same-number one started
/// later.
fn reusable<'a>(running: &'a [Running], remote: &Remote, wanted: Port) -> Option<&'a Running> {
    let to_remote = || running.iter().filter(|r| r.forward.remote == *remote);
    let same = to_remote().find(|r| r.forward.local.port() == remote.port);
    match wanted {
        Port::Same => same,
        Port::Prefer => same.or_else(|| to_remote().next()),
    }
}

impl Drop for LocalForwards {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            // Its runtime drops every task as it ends: listeners close and
            // each carried connection closes its forward.
            let _ = thread.join();
        }
    }
}

/// One forward's listeners. Fields drop in order, so `_closing` tells
/// [`Running`] only once every listener is closed.
struct Accepting {
    listeners: Vec<TcpListener>,
    /// The listener asked first next time, so none starves the others.
    next: usize,
    _closing: mpsc::Sender<()>,
}

impl Accepting {
    async fn next(&mut self) -> io::Result<TcpStream> {
        let count = self.listeners.len();
        let start = self.next;
        let accepted = std::future::poll_fn(|cx| {
            (0..count)
                .map(|offset| (start + offset) % count)
                .find_map(|at| match self.listeners[at].poll_accept(cx) {
                    Poll::Ready(accepted) => Some((at, accepted)),
                    Poll::Pending => None,
                })
                .map_or(Poll::Pending, Poll::Ready)
        })
        .await;
        let (at, accepted) = accepted;
        self.next = (at + 1) % count;
        accepted.map(|(stream, _)| stream)
    }
}

/// What one forward's connections are carried with.
struct Carrier {
    client: Client,
    remote: Remote,
    report: Report,
    /// The failure last reported, until a connection is carried.
    said: Mutex<Option<(Stage, ForwardError)>>,
}

impl Carrier {
    /// Carry every connection the listeners take, until the task is dropped,
    /// which drops every connection still carried.
    async fn accept(self: Arc<Self>, mut accepting: Accepting) {
        let this = self;
        let mut carrying = JoinSet::new();
        loop {
            let accepted = accepting.next().await;
            while carrying.try_join_next().is_some() {}
            match accepted {
                Ok(local) => {
                    carrying.spawn(Arc::clone(&this).carry(local));
                }
                Err(err) => {
                    this.failed(Stage::Accept, ForwardError::Local(err.to_string()));
                    // A full descriptor table fails every accept at once.
                    tokio::time::sleep(ACCEPT_BACKOFF).await;
                }
            }
        }
    }

    /// One accepted connection: ask the server to dial, then pump both ways.
    async fn carry(self: Arc<Self>, local: TcpStream) {
        let epoch = self.client.connection_epoch();
        let opened = match self.remote.unix_path() {
            Some(path) => forward::open_unix(&self.client, path).await,
            None => forward::open(&self.client, &self.remote.host, self.remote.port).await,
        };
        let id = match opened {
            Ok(id) => id,
            Err(error) => {
                // A reset, so the application sees a refusal, not an empty
                // answer.
                let _ = local.set_zero_linger();
                if !lost(&error) {
                    self.failed(Stage::Open, error);
                }
                return;
            }
        };
        self.forget_failure();
        let mut open = Opened {
            client: &self.client,
            epoch,
            id: Some(id),
        };
        let ended = forward::relay(&self.client, id, local).await;
        // The relay closed it.
        open.id = None;
        match ended {
            Err(error) if !lost(&error) && !matches!(error, ForwardError::Local(_)) => {
                self.failed(Stage::Relay, error);
            }
            _ => {}
        }
    }

    fn said(&self) -> std::sync::MutexGuard<'_, Option<(Stage, ForwardError)>> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Report the next failure even when it is the last one again.
    fn forget_failure(&self) {
        *self.said() = None;
    }

    /// Report a failure, unless it is the one last reported: a browser
    /// opens several connections at once, and each meets the same refusal.
    fn failed(&self, stage: Stage, error: ForwardError) {
        let fresh = {
            let mut said = self.said();
            let fresh = said.as_ref() != Some(&(stage, error.clone()));
            *said = Some((stage, error.clone()));
            fresh
        };
        if fresh {
            (self.report)(Failure {
                remote: self.remote.clone(),
                stage,
                error,
            });
        }
    }
}

/// The phux connection is down: said once by the client's status, not per
/// connection.
const fn lost(error: &ForwardError) -> bool {
    matches!(
        error,
        ForwardError::Disconnected | ForwardError::NotConnected
    )
}

/// A forward the server opened, closed when its connection is dropped
/// unfinished: a forward stopped here, or the manager gone.
struct Opened<'a> {
    client: &'a Client,
    epoch: u64,
    id: Option<u64>,
}

impl Drop for Opened<'_> {
    fn drop(&mut self) {
        let Some(id) = self.id else {
            return;
        };
        // An id from an earlier connection may name another forward now.
        if self.client.connection_epoch() == self.epoch {
            let _ = self
                .client
                .with_control(|control| control.forward_close(id));
        }
    }
}

#[cfg(test)]
mod tests;

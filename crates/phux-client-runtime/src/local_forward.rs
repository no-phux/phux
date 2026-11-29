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

pub mod link;

use std::fmt;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream as StdTcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::task::Poll;
use std::time::Duration;

use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::oneshot;
use tokio::task::{AbortHandle, JoinSet};

pub use self::link::LoopbackLink;
use crate::control::Status;
use crate::control::forward::{self, ForwardError};
use crate::runtime::Client;

/// What a forward reaches: a host as the server dials it, and a port.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Remote {
    /// `localhost`, `127.0.0.1`, `::1`, or a target the server's
    /// `[forward] allow` lists.
    pub host: String,
    /// The port there.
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
}

impl fmt::Display for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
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
    accepting: AbortHandle,
    /// Disconnects once the task, and with it every listener, is gone.
    closed: mpsc::Receiver<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.accepting.abort();
        // Wakes when the sender drops, which is after the listeners do.
        let _ = self.closed.recv_timeout(STOP_DEADLINE);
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
        Ok(Self {
            client,
            report,
            handle,
            running: Mutex::new(Vec::new()),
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
        if let Some(found) = running.iter().find(|r| r.forward.remote == remote) {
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
        let carrier = Carrier {
            client: self.client.clone(),
            remote: remote.clone(),
            report: Arc::clone(&self.report),
            said: Mutex::new(None),
        };
        let (closing, closed) = mpsc::channel();
        let accepting = Accepting {
            listeners,
            next: 0,
            _closing: closing,
        };
        let accepting = self.handle.spawn(carrier.accept(accepting)).abort_handle();
        Ok(Running {
            forward: Forward { local, remote },
            accepting,
            closed,
        })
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

/// Listen on this machine's loopback for a forward of `port`: on `port`
/// itself when no program here serves it, else ([`Port::Prefer`]) on a port
/// the system picks. `[::1]` joins `127.0.0.1` when the machine has it, so
/// `localhost` reaches the forward first whichever family a browser tries.
fn bind_loopback(port: u16, wanted: Port) -> Result<Vec<TcpListener>, EnsureError> {
    let listen = |err: io::Error| EnsureError::Listen(err.to_string());
    match bind_same(port) {
        Ok(same) => return Ok(same),
        Err(err) if err.kind() != io::ErrorKind::AddrInUse => return Err(listen(err)),
        Err(_) if wanted == Port::Same => return Err(EnsureError::PortTaken(port)),
        Err(_) => {}
    }
    bind_elsewhere().map_err(listen)
}

/// Both loopbacks at a port the system picks; `[::1]` is best effort, as a
/// link that names it needs it and `localhost` does not.
fn bind_elsewhere() -> io::Result<Vec<TcpListener>> {
    let v4 = listen_on(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), Reuse::No)?;
    let picked = v4.local_addr()?.port();
    let mut listeners = vec![v4];
    if let Ok(v6) = listen_on(SocketAddr::from((Ipv6Addr::LOCALHOST, picked)), Reuse::No) {
        listeners.push(v6);
    }
    Ok(listeners)
}

/// Both loopbacks at `port`, unless a program here serves it
/// (`AddrInUse`). An exclusive bind refuses a port anything listens on,
/// a wildcard listener included, but also one where only the `TIME_WAIT`
/// connections of a stopped forward linger. Only when nothing answers on
/// it is it bound again stepping over those, since on macOS that bind
/// would also stack over a wildcard listener.
fn bind_same(port: u16) -> io::Result<Vec<TcpListener>> {
    match bind_both(port, Reuse::No) {
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => {}
        bound => return bound,
    }
    if served_here(port) {
        return Err(io::ErrorKind::AddrInUse.into());
    }
    bind_both(port, Reuse::TimeWait)
}

/// Whether a program here answers on `port` at either loopback address.
fn served_here(port: u16) -> bool {
    let answers = |addr: SocketAddr| {
        // Loopback refuses at once; the deadline only bounds a stall.
        StdTcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
    };
    answers(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        || answers(SocketAddr::from((Ipv6Addr::LOCALHOST, port)))
}

fn bind_both(port: u16, reuse: Reuse) -> io::Result<Vec<TcpListener>> {
    let v4 = listen_on(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), reuse)?;
    match listen_on(SocketAddr::from((Ipv6Addr::LOCALHOST, port)), reuse) {
        Ok(v6) => Ok(vec![v4, v6]),
        // No IPv6 loopback here: nothing can hold the port on it either.
        Err(err) if err.kind() == io::ErrorKind::AddrNotAvailable => Ok(vec![v4]),
        Err(err) => Err(err),
    }
}

/// Whether a bind may share its port with what lingers there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reuse {
    /// Fail while anything holds the port.
    No,
    /// `SO_REUSEADDR`: step over `TIME_WAIT` connections.
    TimeWait,
}

fn listen_on(addr: SocketAddr, reuse: Reuse) -> io::Result<TcpListener> {
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    socket.set_reuseaddr(reuse == Reuse::TimeWait)?;
    socket.bind(addr)?;
    socket.listen(1024)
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
    async fn accept(self, mut accepting: Accepting) {
        let this = Arc::new(self);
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
        let id = match forward::open(&self.client, &self.remote.host, self.remote.port).await {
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
        self.carried();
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

    fn carried(&self) {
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

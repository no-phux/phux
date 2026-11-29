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

pub mod link;

use std::fmt;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;

use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::oneshot;
use tokio::task::{AbortHandle, JoinSet};

pub use self::link::LoopbackLink;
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

/// A connection a forward could not carry, for whoever is watching. A lost
/// phux connection is not one: the client's own status says so.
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

/// A forward and the task accepting for it; dropped, it stops.
struct Running {
    forward: Forward,
    accepting: AbortHandle,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.accepting.abort();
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
    /// here: the same port when it is free on this machine's loopback (a
    /// sign-in that comes back to it, or a page that calls a fixed port,
    /// needs that), another one otherwise. A forward already running for it
    /// is reused.
    ///
    /// The server is asked first, so a refusal (no `FORWARD_TCP`, no
    /// `input@global`, nothing listening there) is this call's error rather
    /// than a page that never loads.
    ///
    /// # Errors
    /// The server's refusal, or [`ForwardError::Local`] when nothing here can
    /// listen.
    pub async fn ensure(&self, port: u16) -> Result<SocketAddr, ForwardError> {
        let remote = Remote::loopback(port);
        let probe = forward::open(&self.client, &remote.host, port).await?;
        // Nobody waits for the answer.
        let _ = self
            .client
            .with_control(|control| control.forward_close(probe));
        self.reuse_or_start(remote)
            .map_err(|err| ForwardError::Local(err.to_string()))
    }

    /// The forward to `remote` on this machine's loopback, started unless
    /// one runs. Two callers racing to start one end up sharing the first.
    fn reuse_or_start(&self, remote: Remote) -> io::Result<SocketAddr> {
        if let Some(local) = self.running_to(&remote) {
            return Ok(local);
        }
        let listeners = {
            let _runtime = self.handle.enter();
            bind_loopback(remote.port)?
        };
        let mut running = self.lock();
        if let Some(found) = running.iter().find(|r| r.forward.remote == remote) {
            // The other caller won; these listeners close unused.
            return Ok(found.forward.local);
        }
        let started = self.start(listeners, remote)?;
        let local = started.forward.local;
        running.push(started);
        drop(running);
        Ok(local)
    }

    fn running_to(&self, remote: &Remote) -> Option<SocketAddr> {
        let running = self.lock();
        running
            .iter()
            .find(|r| r.forward.remote == *remote)
            .map(|r| r.forward.local)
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

    /// Stop the forward listening on `local`, closing what it carries.
    /// False when none does.
    pub fn close(&self, local: SocketAddr) -> bool {
        let mut running = self.lock();
        let before = running.len();
        running.retain(|r| r.forward.local != local);
        running.len() != before
    }

    /// Stop every forward.
    pub fn close_all(&self) {
        self.lock().clear();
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
        };
        let accepting = self.handle.spawn(carrier.accept(listeners)).abort_handle();
        Ok(Running {
            forward: Forward { local, remote },
            accepting,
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

/// Listen on this machine's loopback at `port` when nothing here holds it on
/// either family, else on a port the system picks. `[::1]` joins `127.0.0.1`
/// when the machine has it, so `localhost` reaches the forward first
/// whichever family a browser tries.
fn bind_loopback(port: u16) -> io::Result<Vec<TcpListener>> {
    if let Ok(same) = bind_both(port) {
        return Ok(same);
    }
    let v4 = listen_exclusive(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
    let picked = v4.local_addr()?.port();
    let mut listeners = vec![v4];
    // Best effort: a link that names `[::1]` needs it, `localhost` does not.
    if let Ok(v6) = listen_exclusive(SocketAddr::from((Ipv6Addr::LOCALHOST, picked))) {
        listeners.push(v6);
    }
    Ok(listeners)
}

fn bind_both(port: u16) -> io::Result<Vec<TcpListener>> {
    let v4 = listen_exclusive(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
    match listen_exclusive(SocketAddr::from((Ipv6Addr::LOCALHOST, port))) {
        Ok(v6) => Ok(vec![v4, v6]),
        // No IPv6 loopback here: nothing can hold the port on it either.
        Err(err) if err.kind() == io::ErrorKind::AddrNotAvailable => Ok(vec![v4]),
        Err(err) => Err(err),
    }
}

/// A listener on `addr` that fails while anything here listens on its port,
/// a wildcard listener included: without `SO_REUSEADDR`, so a forward never
/// takes over a port a local program serves.
fn listen_exclusive(addr: SocketAddr) -> io::Result<TcpListener> {
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    socket.set_reuseaddr(false)?;
    socket.bind(addr)?;
    socket.listen(1024)
}

/// What one forward's connections are carried with.
struct Carrier {
    client: Client,
    remote: Remote,
    report: Report,
}

impl Carrier {
    /// Carry every connection the listeners take, until the task is dropped,
    /// which drops every connection still carried.
    async fn accept(self, listeners: Vec<TcpListener>) {
        let this = Arc::new(self);
        let mut carrying = JoinSet::new();
        loop {
            let accepted = std::future::poll_fn(|cx| {
                listeners
                    .iter()
                    .find_map(|listener| match listener.poll_accept(cx) {
                        Poll::Ready(accepted) => Some(accepted),
                        Poll::Pending => None,
                    })
                    .map_or(Poll::Pending, Poll::Ready)
            })
            .await;
            while carrying.try_join_next().is_some() {}
            match accepted {
                Ok((local, _)) => {
                    carrying.spawn(Arc::clone(&this).carry(local));
                }
                Err(err) => this.failed(Stage::Accept, ForwardError::Local(err.to_string())),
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

    fn failed(&self, stage: Stage, error: ForwardError) {
        (self.report)(Failure {
            remote: self.remote.clone(),
            stage,
            error,
        });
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
mod tests {
    #![allow(clippy::unwrap_used, reason = "test assertions")]

    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

    use super::bind_loopback;

    /// A port nothing here holds, as far as anyone can know.
    fn free_port() -> u16 {
        std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn bound(port: u16) -> Vec<SocketAddr> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _context = runtime.enter();
        let listeners = bind_loopback(port).unwrap();
        listeners.iter().map(|l| l.local_addr().unwrap()).collect()
    }

    #[test]
    fn a_free_port_is_kept_on_both_loopbacks() {
        let port = free_port();
        let bound = bound(port);
        assert_eq!(bound[0], SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
        assert!(bound.iter().all(|addr| addr.port() == port), "{bound:?}");
    }

    #[test]
    fn a_port_anything_here_holds_is_left_to_it() {
        // Each way a local program can hold it: either loopback, or every
        // address.
        let holders: [SocketAddr; 3] = [
            (Ipv4Addr::LOCALHOST, 0).into(),
            (Ipv6Addr::LOCALHOST, 0).into(),
            (Ipv4Addr::UNSPECIFIED, 0).into(),
        ];
        for holder in holders {
            let Ok(held) = std::net::TcpListener::bind(holder) else {
                continue; // no IPv6 loopback on this machine
            };
            let port = held.local_addr().unwrap().port();
            let bound = bound(port);
            assert!(bound[0].ip().is_loopback(), "{bound:?}");
            assert!(
                bound.iter().all(|addr| addr.port() != port),
                "{holder}: {bound:?}"
            );
        }
    }
}

//! The ports of this computer that reach some of the server's.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use phux_client_runtime::local_forward::{Port, Remote, bind_loopback};
use phux_config::machine_policy::MachinePolicy;
use phux_protocol::forward::ForwardSpec;
use phux_protocol::v2::forward::{OPEN, Reach};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{AbortHandle, JoinSet};

use super::calls::{Calls, Failed};
use super::carry::carry;
use crate::commands::forward::{Plan, Spec};

/// How long to wait after no connection could be taken: there may be no room
/// for another file.
const AGAIN: Duration = Duration::from_millis(250);

/// One port, on every address where it listens. Dropped, it is free again.
pub(super) struct Here {
    pub(super) at: SocketAddr,
    ways: Ways,
    listens: Vec<AbortHandle>,
}

/// What each connection to it is carried with. A clone is of the same port.
#[derive(Clone)]
struct Ways {
    to: Reach,
    server: watch::Receiver<Option<Calls>>,
    /// Why the last one was refused. A page opens several at once.
    said: Arc<Mutex<Option<String>>>,
}

impl Drop for Here {
    fn drop(&mut self) {
        for listens in &self.listens {
            listens.abort();
        }
    }
}

/// Listen for all that `plan` has, or say why one can't.
pub(super) fn all(plan: &Plan, server: &watch::Sender<Option<Calls>>) -> Result<Vec<Here>, String> {
    let policy = MachinePolicy::read();
    let policy = policy.transport("forward", None);
    policy.map_err(|why| format!("cannot listen: {why}"))?;
    let mut all = Vec::new();
    for spec in &plan.local {
        let at = || format!("{}:{}", spec.bind, spec.local_port);
        let listens = listen(spec).map_err(|why| format!("cannot listen on {}: {why}", at()))?;
        all.push(Here::new(vec![listens], reach(spec), server)?);
    }
    // A pane's port keeps its number here when that is free.
    for &port in &plan.pane_ports {
        let listens = bind_loopback(port, Port::Prefer);
        let listens =
            listens.map_err(|why| format!("cannot forward the pane's port {port}: {why}"))?;
        let host = "localhost".to_owned();
        all.push(Here::new(listens, Reach::Tcp { host, port }, server)?);
    }
    Ok(all)
}

fn listen(spec: &Spec) -> std::io::Result<TcpListener> {
    let listener = std::net::TcpListener::bind((spec.bind.as_str(), spec.local_port))?;
    listener.set_nonblocking(true)?;
    TcpListener::from_std(listener)
}

fn reach(spec: &Spec) -> Reach {
    let host = spec.host.clone();
    if spec.unix {
        Reach::Unix(host)
    } else {
        let port = spec.port;
        Reach::Tcp { host, port }
    }
}

impl Here {
    fn new(
        listens: Vec<TcpListener>,
        to: Reach,
        server: &watch::Sender<Option<Calls>>,
    ) -> Result<Self, String> {
        let at = listens.first().map(TcpListener::local_addr);
        let at = at.and_then(Result::ok).ok_or("nothing listens")?;
        let ways = Ways {
            to,
            server: server.subscribe(),
            said: Arc::default(),
        };
        let listens = listens.into_iter();
        let listens = listens.map(|one| tokio::spawn(ways.clone().take_all(one)).abort_handle());
        Ok(Self {
            at,
            listens: listens.collect(),
            ways,
        })
    }

    pub(super) fn to(&self) -> Remote {
        self.ways.listed()
    }

    /// As the server lists it.
    pub(super) fn spec(&self) -> ForwardSpec {
        let to = self.to();
        ForwardSpec {
            listen_host: self.at.ip().to_string(),
            listen_port: self.at.port(),
            host: to.host,
            port: to.port,
        }
    }
}

impl Ways {
    fn listed(&self) -> Remote {
        match &self.to {
            Reach::Tcp { host, port } => Remote {
                host: host.clone(),
                port: *port,
            },
            Reach::Unix(path) => Remote::unix(path.clone()),
        }
    }

    /// Take every connection. All that it carries ends with this.
    async fn take_all(self, listener: TcpListener) {
        let mut carried = JoinSet::new();
        loop {
            let taken = listener.accept().await;
            while carried.try_join_next().is_some() {}
            match taken {
                Ok((stream, peer)) => {
                    let policy = MachinePolicy::read();
                    if let Err(why) = policy.address(true, Some(peer.ip())) {
                        self.warn(&why.to_string());
                        continue;
                    }
                    carried.spawn(self.clone().take(stream));
                }
                Err(why) => {
                    self.warn(&format!("a connection was not taken: {why}"));
                    tokio::time::sleep(AGAIN).await;
                }
            }
        }
    }

    async fn take(self, stream: TcpStream) {
        // A key should not wait for the next one.
        drop(stream.set_nodelay(true));
        let calls = self.server.borrow().clone();
        let opened = match &calls {
            Some(calls) => calls.call(OPEN, &self.to).get::<u64>().await,
            None => Err(Failed::Lost),
        };
        let (calls, id) = match (calls, opened) {
            (Some(calls), Ok(id)) => (calls, id),
            (_, opened) => {
                // A program sees that it was refused, and no empty answer.
                drop(stream.set_zero_linger());
                if let Err(Failed::Refused(why)) = opened {
                    self.warn(&format!("refused: {why}"));
                }
                return;
            }
        };
        *self.said() = None;
        if let Err(Failed::Refused(why)) = carry(calls, id, stream).await {
            self.warn(&why);
        }
    }

    fn said(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Say it, unless it was the last thing that was said.
    fn warn(&self, why: &str) {
        let last = self.said().replace(why.to_owned());
        if last.as_deref() != Some(why) {
            warn!("{}: {why}", self.listed());
        }
    }
}

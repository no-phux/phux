//! The ports of this computer that reach some of the server's.

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use phux_client_runtime::local_forward::Remote;
use phux_config::machine_policy::MachinePolicy;
use phux_protocol::forward::ForwardSpec;
use phux_protocol::v2::forward::{OPEN, Reach};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{AbortHandle, JoinSet};

use super::calls::{Calls, Failed};
use super::carry::carry;

/// How long to wait after no connection could be taken: there may be no room
/// for another file.
const AGAIN: Duration = Duration::from_millis(250);

/// Told, from another task, why something was not carried.
pub type Say = Arc<dyn Fn(String) + Send + Sync>;

/// How the connections to a port here are carried.
#[derive(Clone)]
pub struct How {
    /// The server, while it is there.
    pub server: watch::Receiver<Option<Calls>>,
    /// How long a connection waits for the server to be there.
    pub waits: Duration,
    /// Hears what fails, each thing once in a row.
    pub say: Say,
}

impl std::fmt::Debug for How {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("How")
            .field("waits", &self.waits)
            .finish_non_exhaustive()
    }
}

/// One port, on every address where it listens. Dropped, it is free again.
#[derive(Debug)]
pub struct Here {
    /// Where.
    pub at: SocketAddr,
    ways: Ways,
    listens: Vec<AbortHandle>,
}

/// What each connection to it is carried with. A clone is of the same port.
#[derive(Debug, Clone)]
struct Ways {
    to: Reach,
    how: How,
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

impl Here {
    /// Take what connects to these from now on, for `to` there.
    ///
    /// # Errors
    ///
    /// None of them listens.
    pub fn new(listens: Vec<TcpListener>, to: Reach, how: How) -> io::Result<Self> {
        let first = listens.first().ok_or(io::ErrorKind::AddrNotAvailable)?;
        let at = first.local_addr()?;
        let ways = Ways {
            to,
            how,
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

    /// What it reaches there.
    #[must_use]
    pub fn to(&self) -> Remote {
        self.ways.listed()
    }

    /// As the server lists it.
    #[must_use]
    pub fn spec(&self) -> ForwardSpec {
        let to = self.to();
        ForwardSpec {
            listen_host: self.at.ip().to_string(),
            listen_port: self.at.port(),
            host: to.host,
            port: to.port,
        }
    }
}

/// Listen anew where `ended` did. iOS takes the listeners of an app that it
/// suspended; the page that was opened still calls that address. None while
/// it listens yet, for then the address is not free.
async fn again(ended: &TcpListener) -> Option<TcpListener> {
    TcpListener::bind(ended.local_addr().ok()?).await.ok()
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
    async fn take_all(self, mut listener: TcpListener) {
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
                    if let Some(another) = again(&listener).await {
                        listener = another;
                        continue;
                    }
                    self.warn(&format!("a connection was not taken: {why}"));
                    tokio::time::sleep(AGAIN).await;
                }
            }
        }
    }

    /// The server, if it is there in time.
    async fn server(&self) -> Option<Calls> {
        let mut server = self.how.server.clone();
        let comes = server.wait_for(Option::is_some);
        let there = tokio::time::timeout(self.how.waits, comes).await;
        there.ok()?.ok()?.clone()
    }

    async fn take(self, stream: TcpStream) {
        // A key should not wait for the next one.
        drop(stream.set_nodelay(true));
        let calls = self.server().await;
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
            (self.how.say)(format!("{}: {why}", self.listed()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;

    use super::*;

    /// As iOS does it to an app that it suspended. Only Linux can shut down a
    /// listener, so this is a socket that never listened, at the same address.
    #[tokio::test]
    async fn a_listener_that_the_system_took_is_there_again() -> io::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let gone = TcpStream::connect(listener.local_addr()?).await?;
        let (taken, _) = listener.accept().await?;
        drop((listener, gone));
        let taken = OwnedFd::from(taken.into_std()?);
        let listener = TcpListener::from_std(taken.into())?;
        let (_server, there) = watch::channel(None);
        let how = How {
            server: there,
            waits: Duration::ZERO,
            say: Arc::new(|why| panic!("{why}")),
        };
        let to = Reach::Tcp {
            host: "localhost".to_owned(),
            port: 1,
        };
        let here = Here::new(vec![listener], to, how)?;
        let comes = async {
            while TcpStream::connect(here.at).await.is_err() {
                tokio::task::yield_now().await;
            }
        };
        let again = tokio::time::timeout(Duration::from_secs(5), comes).await;
        assert!(again.is_ok(), "it listens again");
        Ok(())
    }
}

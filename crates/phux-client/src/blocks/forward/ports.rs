//! [`Ports`]: the ports that a program which draws has forwarded.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use phux_client_runtime::Target;
use phux_client_runtime::local_forward::{EnsureError, Forward, Port, Remote, bind_loopback};
use phux_config::machine_policy::MachinePolicy;
use phux_protocol::forward::ForwardListener;
use phux_protocol::v2::client::Hello;
use phux_protocol::v2::forward::{ANNOUNCE, NEXT, Named, News, Reach, STOP};
use tokio::sync::{Notify, oneshot, watch};
use tokio::time::{Instant, sleep, timeout};

use super::calls::{Calls, Failed};
use super::here::{Here, How};
use crate::blocks::computer::{Tries, Wake};
use crate::blocks::line::Line;
use crate::blocks::link::Link;

/// How long a connection to a port here waits for the server: the first one
/// comes before the way there is made.
const WAITS: Duration = Duration::from_secs(20);

/// The server answers within 20 s that there was no news. One that says
/// nothing for longer is gone.
const HEARS: Duration = Duration::from_secs(30);

/// A connection that was up for less has not earned a try at once.
const WAS_UP: Duration = Duration::from_secs(1);

/// What a person is told of a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// Something did not come through, and why.
    Failed(String),
    /// Another client ended this one.
    Stopped(Forward),
}

/// Ports of one computer, forwarded for as long as somebody has this.
///
/// It never waits, and says by a [`Wake`] that there is something to hear.
/// They have a connection of their own, which is made with the first port and
/// again whenever it breaks: what a page loads is not in the way of the
/// screen.
#[derive(Debug)]
pub struct Ports {
    shared: Arc<Shared>,
    runtime: tokio::runtime::Handle,
    how: How,
    /// Dropped, all of them end.
    _left: oneshot::Sender<()>,
}

struct Shared {
    ports: Mutex<Vec<One>>,
    said: Mutex<Vec<Said>>,
    /// There is another port, or one less.
    changed: Notify,
    /// The way there may be another one now.
    moved: Notify,
    wake: Wake,
}

#[derive(Debug)]
struct One {
    here: Here,
    /// How the server lists it.
    listed: Listed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listed {
    /// It was not told of it on this connection.
    NotYet,
    /// It lists only so many of one client. The others work as well.
    No,
    As(u64),
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared").finish_non_exhaustive()
    }
}

impl One {
    fn forward(&self) -> Forward {
        Forward {
            local: self.here.at,
            remote: self.here.to(),
        }
    }

    /// Whether it reaches this port there from one that will do here.
    fn serves(&self, port: u16, wanted: Port) -> bool {
        self.here.to() == Remote::loopback(port)
            && (wanted == Port::Prefer || self.here.at.port() == port)
    }
}

impl Ports {
    /// Of the computer at `target`, greeted as `name`.
    ///
    /// # Errors
    ///
    /// The system has no thread for it.
    pub fn new(target: Target, name: &str, tries: Tries, wake: Wake) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            ports: Mutex::default(),
            said: Mutex::default(),
            changed: Notify::new(),
            moved: Notify::new(),
            wake,
        });
        let (server, there) = watch::channel(None);
        let says = Arc::clone(&shared);
        let how = How {
            server: there,
            waits: WAITS,
            say: Arc::new(move |why| says.say(Said::Failed(why))),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        let (left, is_left) = oneshot::channel();
        let keep = Keep {
            shared: Arc::clone(&shared),
            server,
            target,
            name: name.to_owned(),
            tries,
        };
        let thread = std::thread::Builder::new().name("phux-ports".to_owned());
        thread.spawn(move || {
            runtime.block_on(async {
                tokio::select! {
                    () = keep.run() => {}
                    _ = is_left => {}
                }
            });
            // A name that is still looked up does not hold it.
            runtime.shutdown_background();
        })?;
        Ok(Self {
            shared,
            runtime: handle,
            how,
            _left: left,
        })
    }

    /// Have `port` of the computer here, on the same number where that is
    /// free or `wanted`. One that is there already serves again.
    ///
    /// # Errors
    ///
    /// Nothing here can listen for it.
    pub fn open(&self, port: u16, wanted: Port) -> Result<SocketAddr, EnsureError> {
        let refused = |why: std::io::Error| EnsureError::Listen(why.to_string());
        let policy = MachinePolicy::read().transport("forward", None);
        policy.map_err(refused)?;
        let mut ports = self.shared.ports();
        // The one with the same number first: a page may call it by that.
        let at = |wanted| ports.iter().find(|one| one.serves(port, wanted));
        if let Some(one) = at(Port::Same).or_else(|| at(wanted)) {
            // Somebody wants it again: what kept it from the server may be over.
            self.shared.changed.notify_one();
            return Ok(one.here.at);
        }
        let _runtime = self.runtime.enter();
        let to = Remote::loopback(port);
        let reach = Reach::Tcp {
            host: to.host,
            port,
        };
        let here = Here::new(bind_loopback(port, wanted)?, reach, self.how.clone());
        let here = here.map_err(refused)?;
        let local = here.at;
        ports.push(One {
            here,
            listed: Listed::NotYet,
        });
        drop(ports);
        self.shared.changed.notify_one();
        Ok(local)
    }

    /// All of them, the oldest first.
    #[must_use]
    pub fn list(&self) -> Vec<Forward> {
        self.shared.ports().iter().map(One::forward).collect()
    }

    /// End the one that listens at `local`, and all that it carries. False:
    /// there is none.
    #[must_use]
    pub fn close(&self, local: SocketAddr) -> bool {
        let mut ports = self.shared.ports();
        let Some(at) = ports.iter().position(|one| one.here.at == local) else {
            return false;
        };
        let one = ports.remove(at);
        drop(ports);
        if let Listed::As(id) = one.listed {
            stop(self.how.server.borrow().as_ref(), id);
        }
        self.shared.changed.notify_one();
        true
    }

    /// What there is to tell a person since the last call.
    #[must_use]
    pub fn said(&self) -> Vec<Said> {
        std::mem::take(&mut *lock(&self.shared.said))
    }

    /// The app came back, or the network is another one: make the way anew.
    pub fn moved(&self) {
        self.shared.moved.notify_one();
    }
}

impl Drop for Ports {
    /// Each port has a way to say what fails, which holds the list they are in.
    fn drop(&mut self) {
        self.shared.ports().clear();
    }
}

/// Have the server list it no more. Nobody waits for the answer.
fn stop(server: Option<&Calls>, id: u64) {
    if let Some(calls) = server {
        drop(calls.call(STOP, &Named { id }));
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn ports(&self) -> MutexGuard<'_, Vec<One>> {
        lock(&self.ports)
    }

    fn say(&self, said: Said) {
        lock(&self.said).push(said);
        (self.wake)();
    }

    /// Until there is a port to serve.
    async fn is_wanted(&self) {
        while self.ports().is_empty() {
            self.changed.notified().await;
        }
    }
}

/// Why nothing comes through.
struct Why {
    words: String,
    /// Whether that may pass by itself.
    heals: bool,
}

/// Makes the way there, and makes it again.
struct Keep {
    shared: Arc<Shared>,
    server: watch::Sender<Option<Calls>>,
    target: Target,
    name: String,
    tries: Tries,
}

impl Keep {
    async fn run(self) {
        let mut wait = Duration::ZERO;
        let mut last = None;
        loop {
            self.shared.is_wanted().await;
            let since = Instant::now();
            let why = self.once().await;
            if since.elapsed() >= WAS_UP {
                wait = Duration::ZERO;
            }
            let is_asked = match why {
                None => {
                    last = None;
                    false
                }
                Some(why) => self.failed(why, &mut last).await,
            };
            if is_asked {
                wait = Duration::ZERO;
                continue;
            }
            tokio::select! {
                () = sleep(wait) => {}
                () = self.shared.moved.notified() => {}
            }
            wait = self.tries.ladder.next(wait);
        }
    }

    /// One connection, and why there is none, or no use in it.
    async fn once(&self) -> Option<Why> {
        let line = Line::dial(&self.target, Hello::new(&self.name), self.tries.within).await;
        let refused = match line {
            Ok(line) => self.serve(Link::new(line)).await,
            Err(why) => {
                let words = why.to_string();
                return Some(Why {
                    words,
                    heals: why.is_lost(),
                });
            }
        };
        refused.map(|words| Why {
            words,
            heals: false,
        })
    }

    /// Say why, each reason once. What no wait mends is tried again when
    /// somebody wants a port, or the app came back. True when
    /// that is so, and a person waits for the answer.
    async fn failed(&self, why: Why, last: &mut Option<String>) -> bool {
        if last.as_ref() != Some(&why.words) {
            self.shared.say(Said::Failed(why.words.clone()));
            *last = Some(why.words);
        }
        if why.heals {
            return false;
        }
        tokio::select! {
            () = self.shared.changed.notified() => {}
            () = self.shared.moved.notified() => {}
        }
        *last = None;
        true
    }

    /// Until the connection is gone, or no port is left. Why, if the server
    /// takes none.
    async fn serve(&self, link: Link) -> Option<String> {
        for one in self.shared.ports().iter_mut() {
            one.listed = Listed::NotYet;
        }
        let (calls, over) = Calls::over(link);
        self.server.send_replace(Some(calls.clone()));
        let done = tokio::select! {
            done = self.hear(&calls) => done,
            () = self.tell(&calls) => Failed::Lost,
            () = self.shared.moved.notified() => Failed::Lost,
        };
        self.server.send_replace(None);
        over.abort();
        match done {
            Failed::Refused(why) => Some(why),
            Failed::Lost => None,
        }
    }

    /// Tell the server of every port, while there are any.
    async fn tell(&self, calls: &Calls) {
        while !self.shared.ports().is_empty() {
            let Some((local, spec)) = self.next_unlisted() else {
                self.shared.changed.notified().await;
                continue;
            };
            let listed = match calls.call(ANNOUNCE, &spec).get::<ForwardListener>().await {
                Ok(listed) => Listed::As(listed.id),
                Err(Failed::Refused(_)) => Listed::No,
                // Whoever hears the news says that it is over.
                Err(Failed::Lost) => return,
            };
            self.is_listed(calls, local, listed);
        }
    }

    fn next_unlisted(&self) -> Option<(SocketAddr, phux_protocol::forward::ForwardSpec)> {
        (self.shared.ports().iter())
            .find(|one| one.listed == Listed::NotYet)
            .map(|one| (one.here.at, one.here.spec()))
    }

    fn is_listed(&self, calls: &Calls, local: SocketAddr, listed: Listed) {
        let mut ports = self.shared.ports();
        match ports.iter_mut().find(|one| one.here.at == local) {
            Some(one) => one.listed = listed,
            // It ended before the answer came.
            None => {
                if let Listed::As(id) = listed {
                    stop(Some(calls), id);
                }
            }
        }
    }

    /// Hear of ports that others end, until there is no more to hear.
    async fn hear(&self, calls: &Calls) -> Failed {
        loop {
            let next = calls.read(NEXT, &serde_json::json!({})).get();
            match timeout(HEARS, next).await {
                Ok(Ok(Some(News::Stopped { listener }))) => self.was_stopped(listener),
                Ok(Ok(_)) => {}
                Ok(Err(why)) => return why,
                Err(_) => return Failed::Lost,
            }
        }
    }

    fn was_stopped(&self, listener: u64) {
        let mut ports = self.shared.ports();
        let at = ports
            .iter()
            .position(|one| one.listed == Listed::As(listener));
        let one = at.map(|at| ports.remove(at));
        drop(ports);
        if let Some(one) = one {
            self.shared.say(Said::Stopped(one.forward()));
        }
    }
}

//! Following a 2.0 server for `rex.on`.
//!
//! One connection follows every session. What it hears, and what it reads when
//! it begins, when it missed something or when the server was replaced, goes
//! through [`Known`], which says what is different from before. So a script
//! hears once of what changed while nobody was connected.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError};
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::{EventSent, SessionViewed, ToClient};
use phux_protocol::v2::{self as wire, Change, SessionKey};
use tokio::sync::oneshot;

use super::line::{internal, refused};
use crate::host::{ApiError, EventSink, HostEvent, Listen};
use crate::rex::events::Filter;

mod known;

use known::{Known, any_data};

/// Until a server that is gone is looked for again.
const RETRY: Duration = Duration::from_secs(1);
/// How long `listen` waits until the server is followed.
const READY_WAIT: Duration = Duration::from_secs(5);

/// Starts the thread that follows, and ends the one before.
#[derive(Debug, Default)]
pub(super) struct Listener {
    cancel: RefCell<Option<oneshot::Sender<()>>>,
}

impl Listener {
    /// It returns once the server is followed, so nothing after it is missed,
    /// or after [`READY_WAIT`].
    ///
    /// # Errors
    ///
    /// No server is there at first. One that goes away later is waited for.
    pub(super) fn start(
        &self,
        socket: &Path,
        listen: &Listen,
        sink: EventSink,
    ) -> Result<(), ApiError> {
        let is_first = self.cancel.borrow().is_none();
        let (cancel, cancelled) = oneshot::channel();
        let (ready, is_ready) = std::sync::mpsc::channel();
        let follower = Follower {
            socket: socket.to_path_buf(),
            filter: Filter::new(listen),
            sink,
            ready,
            known: Known::default(),
            has_begun: false,
        };
        std::thread::Builder::new()
            .name("phux-lua-events".to_owned())
            .spawn(move || follower.run(cancelled))
            .map_err(|why| internal(format!("starting the event thread: {why}")))?;
        self.cancel.replace(Some(cancel));
        match is_ready.recv_timeout(READY_WAIT) {
            Ok(Err(why)) if is_first => {
                self.cancel.take();
                Err(refused(&why))
            }
            _ => Ok(()),
        }
    }
}

/// Nobody hears any more.
struct Unheard;

struct Follower {
    socket: PathBuf,
    filter: Filter,
    sink: EventSink,
    /// Hears once whether the server is followed, or why it can't be.
    ready: Sender<Result<(), LinkError>>,
    known: Known,
    /// Whether what was there at first is known. Only then is there news.
    has_begun: bool,
}

impl Follower {
    fn run(mut self, cancelled: oneshot::Receiver<()>) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let Ok(runtime) = runtime else {
            return;
        };
        runtime.block_on(async {
            tokio::select! {
                _ = cancelled => {}
                () = self.follow() => {}
            }
        });
    }

    async fn follow(&mut self) {
        loop {
            match self.watch().await {
                Ok(Unheard) => return,
                Err(why) => {
                    tracing::debug!(%why, "the server is not followed");
                    if !self.has_begun {
                        let _ = self.ready.send(Err(why));
                    }
                }
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    /// Until the connection or whoever listens is gone.
    async fn watch(&mut self) -> Result<Unheard, LinkError> {
        let mut link = Link::connect(&self.socket, "phux-lua").await?;
        // First listen, then read: nothing falls in between.
        let subscribe = ask::Subscribe {
            request_id: link.number(),
            caller: None,
            to: Box::new(wire::Subscription {
                every_session: true,
                // Values of the host change there.
                host: true,
                ..wire::Subscription::default()
            }),
            asked_by: None,
        };
        link.send(subscribe).await?;
        let mut reading = Reading::default();
        self.known.begin();
        reading.host(&mut link).await?;
        loop {
            let mut news = match link.next().await? {
                ToClient::Failed(failed) => return Err(LinkError::Refused(failed.into())),
                ToClient::HostViewed(part) if part.request_id == reading.host => {
                    let more = part.more == Some(true);
                    let news = reading.sessions(&mut link, &mut self.known, &part.view, more);
                    let mut news = news.await?;
                    // Which values changed until now, nobody can say.
                    news.extend((!more).then(any_data));
                    news
                }
                ToClient::SessionViewed(part) => reading.session(&mut self.known, &part)?,
                ToClient::EventSent(event) if is_data(&event) => self.known.hear(&event),
                ToClient::EventSent(event) if reading.is_ahead_of(&event) => Vec::new(),
                ToClient::EventSent(event) if is_missed(&event) => {
                    self.known.begin();
                    reading.host(&mut link).await?;
                    Vec::new()
                }
                ToClient::EventSent(event) => self.known.hear(&event),
                _ => Vec::new(),
            };
            if reading.is_over() && !reading.is_judged {
                reading.is_judged = true;
                news.extend(self.known.lost());
            }
            if self.has_begun && !self.tell(news) {
                return Ok(Unheard);
            }
            if !self.has_begun && reading.is_over() {
                self.has_begun = true;
                let _ = self.ready.send(Ok(()));
            }
        }
    }

    /// Whether anyone still hears.
    fn tell(&self, news: Vec<HostEvent>) -> bool {
        let mut heard = news.into_iter().filter(|event| self.filter.admits(event));
        heard.all(|event| self.sink.send(event))
    }
}

/// A value stands for itself: no reading of a session has it.
fn is_data(event: &EventSent) -> bool {
    matches!(event.event.change.known(), Some(Change::Data { .. }))
}

fn is_missed(event: &EventSent) -> bool {
    !matches!(event.event.change.known(), Some(change) if !matches!(change, Change::Missed))
}

/// What was asked of the server and has not come yet.
#[derive(Debug, Default)]
struct Reading {
    /// The request that reads the host.
    host: u32,
    all_listed: bool,
    listed: Vec<SessionKey>,
    /// Each session that is being read, with what came of it.
    sessions: BTreeMap<SessionKey, Option<wire::SessionView>>,
    /// What none of them has is told.
    is_judged: bool,
}

impl Reading {
    /// Read everything.
    async fn host(&mut self, link: &mut Link) -> Result<(), LinkError> {
        *self = Self {
            host: link.number(),
            ..Self::default()
        };
        let read = ask::HostRead {
            request_id: self.host,
            caller: None,
            asked_by: None,
        };
        link.send(read).await
    }

    fn is_over(&self) -> bool {
        self.all_listed && self.sessions.is_empty()
    }

    /// Whether what is still to be read of a session has this in it: the
    /// server answers in the order in which things happen.
    fn is_ahead_of(&self, event: &EventSent) -> bool {
        let read = |session| self.sessions.contains_key(&session);
        !self.all_listed || event.session.is_some_and(read)
    }

    /// Read each session that the host has, and let go of the others.
    async fn sessions(
        &mut self,
        link: &mut Link,
        known: &mut Known,
        host: &wire::HostView,
        more: bool,
    ) -> Result<Vec<HostEvent>, LinkError> {
        for line in host.sessions.iter().filter(|line| line.host == host.host) {
            let session = line.session.key;
            self.listed.push(session);
            self.sessions.insert(session, None);
            let read = ask::SessionRead {
                request_id: link.number(),
                caller: None,
                session,
                host: None,
                name: None,
                asked_by: None,
            };
            link.send(read).await?;
        }
        if more {
            return Ok(Vec::new());
        }
        self.all_listed = true;
        Ok(known.only(&self.listed))
    }

    /// A part of a session. The blocks of one can come in several.
    fn session(
        &mut self,
        known: &mut Known,
        part: &SessionViewed,
    ) -> Result<Vec<HostEvent>, LinkError> {
        let view = part.view.read();
        let view = view.map_err(|why| LinkError::Nonsense(why.to_string()))?;
        let key = view.session.key;
        let Some(whole) = self.sessions.get_mut(&key) else {
            return Ok(Vec::new());
        };
        match whole {
            None => *whole = Some(view),
            Some(whole) => whole.blocks.extend(view.blocks),
        }
        if part.more == Some(true) {
            return Ok(Vec::new());
        }
        let whole = self.sessions.remove(&key).flatten();
        Ok(whole.map_or_default(|whole| known.read(&whole)))
    }
}

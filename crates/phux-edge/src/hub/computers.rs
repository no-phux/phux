//! What runs on the computers that are linked here, for whoever lists it.
//!
//! The first who asks has a connection opened to each of them, which only
//! looks. It stays open while people ask, so that a list costs one trip there,
//! and it is known of a computer that is away before anybody has to wait for
//! it. A server that nobody asks opens none.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use phux_protocol::ids::SatelliteHost;
use phux_protocol::v2::client::{Hello, HostRead};
use phux_protocol::v2::host::Computer;
use phux_protocol::v2::{FromClient, FromServer, HostView, ToClient};
use phux_protocol::wire::frame::ErrorCode;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};

use super::HubEntry;
use super::link::{BACKOFF_BASE, BACKOFF_CAP, Backoff, RawReader, RawWriter};
use super::way::{Reached, Ways};

/// How long a list waits for a computer that is not known to be away.
const WITHIN: Duration = Duration::from_secs(3);

/// How long the connections stay after the last list.
const STAYS: Duration = Duration::from_mins(10);

/// The connections, by the name of the computer.
#[derive(Debug, Default)]
pub struct Computers(RefCell<BTreeMap<SatelliteHost, One>>);

#[derive(Debug)]
struct One {
    entry: HubEntry,
    asks: mpsc::UnboundedSender<Ask>,
    stays: JoinHandle<()>,
}

type Ask = oneshot::Sender<Seen>;
/// What is there, or why it is not reached.
type Seen = Result<HostView, String>;

impl Drop for One {
    fn drop(&mut self) {
        self.stays.abort();
    }
}

impl Computers {
    /// All that are linked now, each with what is there.
    ///
    /// # Errors
    ///
    /// The config can't be read.
    pub async fn list(&self, reached: &Reached, ways: &Rc<Ways>) -> Result<Vec<Computer>, String> {
        let asked = self.ask(reached, ways)?;
        let within = Instant::now() + WITHIN;
        let mut list = Vec::with_capacity(asked.len());
        for (name, answer) in asked {
            let late = || Err(format!("it did not answer within {} s", WITHIN.as_secs()));
            let seen = timeout_at(within, answer).await;
            let seen = seen.ok().and_then(Result::ok).unwrap_or_else(late);
            let (view, why) = match seen {
                Ok(view) => (Some(view), None),
                Err(why) => (None, Some(why)),
            };
            list.push(Computer { name, view, why });
        }
        Ok(list)
    }

    fn ask(
        &self,
        reached: &Reached,
        ways: &Rc<Ways>,
    ) -> Result<Vec<(String, oneshot::Receiver<Seen>)>, String> {
        self.follow(ways)?;
        let linked = ways.linked()?;
        let mut open = self.0.borrow_mut();
        let asked = linked.iter().map(|(name, entry)| {
            let one = open.entry(name.clone()).or_insert_with(|| {
                let (asks, asked) = mpsc::unbounded_channel();
                let stays = stay(reached.clone(), ways.clone(), name.to_string(), asked);
                One {
                    entry: entry.clone(),
                    asks,
                    stays: tokio::task::spawn_local(stays),
                }
            });
            let (tell, answer) = oneshot::channel();
            // Nobody hears it if that one just ended. The next list opens it anew.
            drop(one.asks.send(tell));
            (name.to_string(), answer)
        });
        Ok(asked.collect())
    }

    /// End those that the config names no more, or reaches in another way.
    ///
    /// # Errors
    ///
    /// The config can't be read.
    pub fn follow(&self, ways: &Ways) -> Result<(), String> {
        let linked = ways.linked()?;
        let mut open = self.0.borrow_mut();
        open.retain(|name, one| !one.asks.is_closed() && linked.get(name) == Some(&one.entry));
        Ok(())
    }

    /// End them all.
    pub fn part(&self) {
        self.0.borrow_mut().clear();
    }
}

/// Be connected to `name`, and say what is there, until nobody asks for long.
async fn stay(
    reached: Reached,
    ways: Rc<Ways>,
    name: String,
    mut asks: mpsc::UnboundedReceiver<Ask>,
) {
    let mut backoff = Backoff::new(BACKOFF_BASE, BACKOFF_CAP);
    let mut asked = Instant::now();
    // Why it is away, once that is known.
    let mut away: Option<String> = None;
    // Who asked while that was not known. The next try answers it.
    let mut waits: Option<Ask> = None;
    while asked.elapsed() < STAYS {
        let mut opened = std::pin::pin!(There::open(&reached, &ways, &name));
        let opened = loop {
            tokio::select! {
                opened = &mut opened => break opened,
                ask = asks.recv(), if away.is_some() => {
                    let (Some(ask), Some(why)) = (ask, &away) else { return };
                    asked = Instant::now();
                    drop(ask.send(Err(why.clone())));
                }
            }
        };
        match opened {
            Ok(mut there) => {
                let since = Instant::now();
                let why = there.serve(waits.take(), &mut asks, &mut asked).await;
                tracing::info!(computer = name, %why, "no longer listed from there");
                backoff.settle_after_loss(since.elapsed());
                // It may only have been started anew.
                away = None;
            }
            Err(why) => {
                if let Some(ask) = waits.take() {
                    drop(ask.send(Err(why.clone())));
                }
                away = Some(why);
            }
        }
        let next = sleep(backoff.next_delay());
        tokio::select! {
            () = next => {}
            // Whoever asks has it tried again now, however long it was to wait.
            ask = asks.recv() => {
                let Some(ask) = ask else { return };
                asked = Instant::now();
                match &away {
                    Some(why) => drop(ask.send(Err(why.clone()))),
                    None => waits = Some(ask),
                }
            }
        }
    }
}

/// A connection to one of them.
struct There {
    from: RawReader,
    to: RawWriter,
    asked: u32,
}

impl There {
    async fn open(reached: &Reached, ways: &Ways, name: &str) -> Result<Self, String> {
        let way = ways.dial(name).await?;
        let hello = Hello {
            only_looks: Some(true),
            ..Hello::new("phux")
        };
        let greeted = ways.greet(way, &framed(hello)?, name).await?;
        let ((from, to), first) = greeted.ok_or("the server there ended")?;
        let first = FromServer::decode(&Bytes::from(first)).map_err(|why| why.to_string())?;
        let FromServer::Client(first) = first else {
            return Err("it gave no welcome".to_owned());
        };
        match first {
            ToClient::HelloOk(hello) => {
                reached(name, hello.host);
                Ok(Self { from, to, asked: 0 })
            }
            ToClient::Failed(no) if no.code == ErrorCode::VersionIncompatible => {
                Err("phux there has to be updated: run `phux update` there".to_owned())
            }
            ToClient::Failed(no) => Err(no.message),
            _ => Err("it gave no welcome".to_owned()),
        }
    }

    /// Answer who asks. Returns why that is over.
    async fn serve(
        &mut self,
        mut first: Option<Ask>,
        asks: &mut mpsc::UnboundedReceiver<Ask>,
        asked: &mut Instant,
    ) -> String {
        loop {
            tokio::select! {
                ask = async {
                    match first.take() {
                        Some(ask) => Some(ask),
                        None => asks.recv().await,
                    }
                } => {
                    let Some(ask) = ask else {
                        return "nobody asks".to_owned();
                    };
                    *asked = Instant::now();
                    match self.read().await {
                        Ok(view) => drop(ask.send(Ok(view))),
                        Err(why) => {
                            drop(ask.send(Err(why.clone())));
                            return why;
                        }
                    }
                }
                // It says what changes there. Whoever asks reads it whole.
                said = said(&mut self.from) => if let Err(why) = said {
                    return why;
                },
                () = self.to.due() => if let Err(why) = self.to.keep_alive().await {
                    return why;
                },
                () = sleep_until(*asked + STAYS) => return "nobody asks".to_owned(),
            }
        }
    }

    async fn read(&mut self) -> Result<HostView, String> {
        self.asked = self.asked.wrapping_add(1);
        let read = HostRead {
            request_id: self.asked,
            caller: None,
            asked_by: None,
        };
        self.to.send(&framed(read)?).await?;
        let late = |_| "it does not answer any more".to_owned();
        timeout(WITHIN, self.parts()).await.map_err(late)?
    }

    async fn parts(&mut self) -> Result<HostView, String> {
        let mut whole: Option<HostView> = None;
        loop {
            let part = match said(&mut self.from).await? {
                ToClient::HostViewed(part) if part.request_id == self.asked => part,
                ToClient::Failed(no) if no.request_id == Some(self.asked) => {
                    return Err(no.message);
                }
                _ => continue,
            };
            let whole = match &mut whole {
                None => whole.insert(*part.view),
                Some(whole) => {
                    whole.sessions.extend(part.view.sessions);
                    whole.clients.extend(part.view.clients);
                    whole
                }
            };
            if part.more != Some(true) {
                return Ok(whole.clone());
            }
        }
    }
}

/// The next that is said there which this phux knows.
async fn said(from: &mut RawReader) -> Result<ToClient, String> {
    loop {
        let frame = from.next().await?.ok_or("the server there ended")?;
        if let Ok(FromServer::Client(said)) = FromServer::decode(&Bytes::from(frame)) {
            return Ok(said);
        }
    }
}

fn framed(message: impl Into<FromClient>) -> Result<BytesMut, String> {
    let mut frame = BytesMut::new();
    let written = message.into().encode(&mut frame);
    written.map_err(|why| why.to_string())?;
    Ok(frame)
}

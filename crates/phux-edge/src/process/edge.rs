//! Lets people in, tells the server of them, and sees that nobody stays whose
//! record was taken back.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::net::IpAddr;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use phux_core::block::HostKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::one_attach::Asked;
use phux_protocol::wire::RemoteListenerSlot;
use phux_protocol::wire::frame::{DetachReason, MAX_PRE_HELLO_FRAME_LEN};
use thiserror::Error;
use tokio::io::AsyncWriteExt as _;
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::guest;
use super::hands::{self, Astray, Kept};
use super::hear::{Deaf, Heard, Lines};
use super::out::Whose;
use super::push::Posts;
use super::record::Record;
use super::seen::Seen;
use super::words::{ToEdge, ToServer, Who};
use crate::audit::{self, Transport};
use crate::auth::ConnectionIdentity;
use crate::hub::SatelliteSource;
use crate::hub::links::Links;
use crate::hub::way::Ways;
use crate::policy::seats::{SEATS, Seats};
use crate::policy::{PolicyEngine, Revocation, WatchedConnection, let_in};
use crate::runtime::listeners::listening::Listening;
use crate::runtime::listeners::one_attach::{self, NoDoor};
use crate::runtime::listeners::{Home, IsBehind, ListenerReport};
use crate::runtime::revocation::Watcher;
use crate::runtime::{ServerEnv, ServerError};
use crate::transport::last::{LAST_WITHIN, over, say_last};
use crate::transport::quic::QuicListener;
use crate::transport::{FrameReader, FrameWriter, HELLO_WITHIN, Incoming, note_accept_error};
use crate::uplink::UplinkSource;

/// How long to wait when no connection can be taken.
const TRIES_AGAIN: Duration = Duration::from_millis(100);

/// How often to look whether all is sent.
const LOOKS_AGAIN: Duration = Duration::from_millis(10);

/// How much may wait to be said. Whoever has more to say waits too.
const WAITS: usize = 64;

/// Why the edge came to its end.
#[derive(Debug, Error)]
pub enum Ended {
    /// The server said so.
    #[error("the server ends it: {0}")]
    Told(String),
    /// The server is not of this build.
    #[error("the server is of build {0}")]
    AnotherBuild(String),
    /// The server can't be heard.
    #[error(transparent)]
    Deaf(#[from] Deaf),
    /// The server can't be told anything.
    #[error("the server can't be told anything: {0}")]
    Mute(#[from] Astray),
    /// Nobody can come in any more.
    #[error("nobody can come in any more: {0}")]
    Closed(String),
}

/// The server that it belongs to, and where its ways out lead.
#[derive(Debug)]
pub struct Around {
    /// The server's own socket, where what comes over an uplink goes.
    pub socket: PathBuf,
    /// The server's folder.
    pub dir: PathBuf,
    /// The computers that are linked here.
    pub linked: SatelliteSource,
    /// Those that this one connects to, so that they reach it.
    pub uplinks: Option<UplinkSource>,
    /// The program that reaches those behind ssh.
    pub ssh: OsString,
    /// Where computers that joined this one have their mail and claims.
    pub work_store: Option<phux_work::Client>,
}

/// The edge, for whoever comes in on a listener.
#[derive(Clone)]
pub struct Edge(pub(super) Rc<Inner>, CancellationToken);

pub(super) struct Inner {
    pub(super) listening: Listening,
    pub(super) policy: Arc<dyn PolicyEngine>,
    comes_first: Box<dyn Fn() -> IsBehind>,
    seats: Rc<Seats>,
    pub(super) guests: RefCell<BTreeMap<u64, Guest>>,
    last: Cell<u64>,
    /// Somebody came, or the server wants the records watched.
    pub(super) comes: Notify,
    /// The round that judges everybody, and the last that is through.
    pub(super) round: Cell<u64>,
    pub(super) judged: watch::Sender<u64>,
    /// Whether they are watched although nobody is here.
    pub(super) watches: Cell<bool>,
    tells: mpsc::Sender<Tell>,
    kept: Rc<RefCell<Kept>>,
    pub(super) reached_at: RefCell<ListenerReport>,
    /// It is known of one more listener what became of it.
    pub(super) recorded: Notify,
    /// Whether the door is open.
    is_open: watch::Sender<bool>,
    pub(super) ways: Rc<Ways>,
    pub(super) links: Rc<Links>,
    pub(super) posts: Posts,
    pub(super) dir: PathBuf,
    /// Which host the server is, once it said so.
    pub(super) host: Cell<Option<HostKey>>,
}

/// Somebody who is here.
pub(super) struct Guest {
    pub(super) proof: WatchedConnection,
    pub(super) ends: Option<oneshot::Sender<Revocation>>,
    /// Ends the way to another computer that it may have.
    pub(super) cut: CancellationToken,
    came: (Transport, Option<IpAddr>),
}

/// A line, and what goes with it.
pub(super) struct Tell {
    pub(super) line: Vec<u8>,
    pub(super) hand: Option<(u64, OwnedFd)>,
}

impl std::fmt::Debug for Edge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Edge")
            .field("listening", &self.0.listening)
            .finish_non_exhaustive()
    }
}

/// Be the edge of the server at the other end of these two, until one of them
/// ends. `comes_first` says whether phux 1.x has the ports that are asked for.
///
/// It has to run in a [`tokio::task::LocalSet`]. Whatever it returns, the process
/// has to end with it: that ends everybody whom it vouched for.
pub async fn serve(
    (words, hands): (UnixStream, UnixStream),
    build: &str,
    (policy, listening): (Arc<dyn PolicyEngine>, Listening),
    seen: &Seen,
    comes_first: Box<dyn Fn() -> IsBehind>,
    around: Around,
) -> Ended {
    let (from, to) = words.into_split();
    let hands = Rc::new(hands);
    let (tells, told) = mpsc::channel(WAITS);
    let mut lines = Lines::new(from);
    let kept = Rc::default();
    let mut tell = std::pin::pin!(tell(to, hands.clone(), Rc::clone(&kept), told));
    let greets = async {
        let edge = build.to_owned();
        if let Some(line) = (ToServer::Edge { edge }).line() {
            drop(tells.send(Tell { line, hand: None }).await);
        }
        match lines.next(&hands).await? {
            Heard::Word(ToEdge::Server { server }, None) if server == build => Ok::<_, Ended>(()),
            Heard::Word(ToEdge::Server { server }, None) => Err(Ended::AnotherBuild(server)),
            _ => Err(Ended::AnotherBuild(
                "that says something else first".to_owned(),
            )),
        }
    };
    tokio::select! {
        why = &mut tell => return why.into(),
        greeted = greets => if let Err(why) = greeted { return why },
    }
    let ways = Ways::new(around.linked, around.ssh, around.work_store);
    let edge = Edge(
        Rc::new(Inner {
            listening: listening.clone(),
            policy,
            comes_first,
            seats: Rc::default(),
            guests: RefCell::default(),
            last: Cell::new(0),
            comes: Notify::new(),
            round: Cell::new(0),
            judged: watch::Sender::new(0),
            watches: Cell::new(false),
            tells,
            kept,
            reached_at: RefCell::default(),
            recorded: Notify::new(),
            is_open: watch::Sender::new(true),
            links: Links::start(&ways, around.uplinks, &around.socket),
            ways,
            posts: Posts::default(),
            dir: around.dir,
            host: Cell::new(None),
        }),
        CancellationToken::new(),
    );
    let ended = tokio::select! {
        why = &mut tell => return why.into(),
        why = edge.hear(&mut lines, &hands) => why,
        () = edge.tell_seen(seen) => Ended::Closed("nobody tells what was seen".to_owned()),
        () = edge.watch(Watcher::new()) => Ended::Closed("nobody watches the records".to_owned()),
        served = listening.serve(&edge) => match served {
            Ok(()) => Ended::Closed("the listeners ended".to_owned()),
            Err(why) => Ended::Closed(why.to_string()),
        },
    };
    edge.1.cancel();
    if matches!(ended, Ended::Told(_)) {
        let empties = async {
            for audit in seen.rest() {
                edge.say(&ToServer::Audit { audit }).await;
            }
            let waiting = || edge.0.tells.capacity() < edge.0.tells.max_capacity();
            while !edge.0.guests.borrow().is_empty() || waiting() {
                tokio::time::sleep(LOOKS_AGAIN).await;
            }
            // What went over the links has its last word on the way.
            edge.0.links.heard().await;
        };
        tokio::select! {
            _ = &mut tell => {}
            _ = tokio::time::timeout(LAST_WITHIN, empties) => {}
        }
        edge.0.links.part().await;
    }
    ended
}

/// Say it all in one order, each descriptor right before its line.
async fn tell(
    mut to: OwnedWriteHalf,
    hands: Rc<UnixStream>,
    kept: Rc<RefCell<Kept>>,
    mut told: mpsc::Receiver<Tell>,
) -> Astray {
    loop {
        let until = kept.borrow().until();
        let told = tokio::select! {
            told = told.recv() => told,
            () = reaches(until) => {
                kept.borrow_mut().ages();
                continue;
            }
        };
        let Some(Tell { line, hand }) = told else {
            return Astray::Gone;
        };
        if let Some((number, fd)) = hand
            && let Err(why) = hands::give(&hands, &kept, number, fd).await
        {
            return why;
        }
        if let Err(why) = to.write_all(&line).await {
            return why.into();
        }
    }
}

/// Never, if there is no such time.
async fn reaches(until: Option<Instant>) {
    match until {
        Some(until) => tokio::time::sleep_until(until).await,
        None => std::future::pending().await,
    }
}

impl Edge {
    pub(super) async fn say(&self, word: &ToServer) {
        if let Some(line) = word.line() {
            self.tell(Tell { line, hand: None }).await;
        }
    }

    /// Nobody hears it any more once the edge ends, and it is ending then.
    pub(super) async fn tell(&self, tell: Tell) {
        drop(self.0.tells.send(tell).await);
    }

    /// A device that is here, and may stay.
    pub(super) fn whose(&self, guest: u64) -> Option<Whose> {
        let guests = self.0.guests.borrow();
        let guest = guests.get(&guest).filter(|guest| guest.ends.is_some())?;
        Some(Whose {
            cut: guest.cut.clone(),
            came: guest.came,
        })
    }

    async fn tell_seen(&self, seen: &Seen) {
        loop {
            let audit = seen.next().await;
            self.say(&ToServer::Audit { audit }).await;
        }
    }

    async fn hear(&self, lines: &mut Lines, hands: &UnixStream) -> Ended {
        loop {
            let heard = lines.next(hands).await;
            if let Some(took) = lines.took() {
                self.say(&ToServer::Took { took }).await;
            }
            let word = match heard {
                Ok(Heard::Word(word, None)) => word,
                Ok(Heard::Word(ToEdge::Carry(asked), Some(fd))) => {
                    self.carries(asked, fd);
                    continue;
                }
                // No other word has a number for one.
                Ok(Heard::Word(_, Some(_))) => continue,
                Ok(Heard::Refused(why)) => {
                    tracing::warn!(%why, "a connection from the server is refused");
                    continue;
                }
                Err(why) => return why.into(),
            };
            match word {
                ToEdge::Hold { hold } => drop(self.0.is_open.send(!hold)),
                ToEdge::Listeners { ask, .. } => self.says_listeners(ask),
                ToEdge::LinksEnd { links_end } => self.ends_with(links_end),
                ToEdge::Blocks { blocks } => self.ends_who_is_left(&blocks),
                ToEdge::Paired { ask, .. } => self.says_paired(ask),
                ToEdge::Computers { ask, .. } => self.says_computers(ask),
                ToEdge::Door { ask, door } => self.opens(ask, &door).await,
                ToEdge::Grant { ask, grant } => self.says_grant(ask, &grant).await,
                ToEdge::Push { push } => self.pushes(&push),
                ToEdge::Config { ask, .. } => self.follows(ask).await,
                // It always comes with a descriptor.
                ToEdge::Carry(_) => {}
                ToEdge::Took { took } => self.0.kept.borrow_mut().took(took),
                ToEdge::Watch { watch } => {
                    self.0.watches.set(watch);
                    self.0.comes.notify_one();
                }
                ToEdge::Ends { ends } => return Ended::Told(ends),
                ToEdge::Server { server } => return Ended::AnotherBuild(server),
            }
        }
    }

    /// Open a way in for one attach, which closes with this edge.
    async fn opens(&self, ask: u64, asked: &Asked) {
        let opened = if self.0.listening.is_local() {
            Err(NoDoor::Local)
        } else {
            let home = Self(self.0.clone(), self.1.child_token());
            one_attach::open(home, asked.port_range, asked.linger_secs)
        };
        let (door, why) = match opened {
            Ok(door) => (Some(door.into()), None),
            Err(why) => (None, Some(why.to_string())),
        };
        self.say(&ToServer::Door { ask, door, why }).await;
    }

    /// What `accept` gives while the door is open.
    async fn taken<T>(&self, accept: impl AsyncFn() -> T) -> T {
        let mut is_open = self.0.is_open.subscribe();
        loop {
            drop(is_open.wait_for(|is_open| *is_open).await);
            tokio::select! {
                biased;
                Ok(_) = is_open.wait_for(|is_open| !*is_open) => {}
                taken = accept() => return taken,
            }
        }
    }

    async fn let_in<R: FrameReader, W: FrameWriter>(
        self,
        mut reader: R,
        to: W,
        identity: ConnectionIdentity,
    ) {
        let of = identity.credential.as_ref();
        let device = || Some(of.map_or_else(String::new, |credential| credential.id.clone()));
        let Some(_seat) = self.0.seats.take(device(), SEATS) else {
            refused(&identity, "connections");
            // A few more hear why, and the rest nothing.
            let Some(_seat) = self.0.seats.take(device(), SEATS + 4) else {
                return;
            };
            let last = over(None, "too many connections of one device");
            return say_last(to, &mut reader, last).await;
        };
        let grant = let_in(&*self.0.policy, &identity).await;
        let who = grant.and_then(|grant| Some((Who::of(&identity, &grant)?, grant)));
        let Some((who, grant)) = who else {
            refused(&identity, "record");
            let Some(last) = not_let_in(&mut reader).await else {
                return;
            };
            return say_last(to, &mut reader, last).await;
        };
        let number = self.0.last.get() + 1;
        self.0.last.set(number);
        let line = ToServer::Comes {
            comes: number,
            fd: number,
            who,
        };
        let pair = guest::pair().inspect_err(|error| {
            tracing::error!(%error, "somebody can't be let in now");
        });
        let (Some(line), Ok((ours, theirs))) = (line.line(), pair) else {
            let last = over(None, "this computer can't take another connection now");
            return say_last(to, &mut reader, last).await;
        };
        let (ends, ended) = oneshot::channel();
        let came = (
            Transport::of(identity.peer.transport),
            identity.peer.source_addr,
        );
        let proof = WatchedConnection {
            grant,
            bearer: identity.bearer,
        };
        let record = Record::of(&self, number, &proof);
        let guest = Guest {
            proof,
            ends: Some(ends),
            cut: CancellationToken::new(),
            came,
        };
        let hand = Some((number, theirs));
        self.tell(Tell { line, hand }).await;
        // Only now can they be told that somebody has to go whom they know.
        self.0.guests.borrow_mut().insert(number, guest);
        let _here = Here(&self, number);
        self.0.comes.notify_one();
        guest::carry(reader, to, ours, (&record, ended)).await;
    }
}

/// Takes somebody out of the list who has left.
struct Here<'a>(&'a Edge, u64);

impl Drop for Here<'_> {
    fn drop(&mut self) {
        self.0.0.guests.borrow_mut().remove(&self.1);
    }
}

/// What to say to somebody who is not let in, once they said hello. `None` when
/// they did not.
async fn not_let_in<R: FrameReader>(reader: &mut R) -> Option<bytes::BytesMut> {
    let first = reader.read_frame_capped(MAX_PRE_HELLO_FRAME_LEN);
    let first = tokio::time::timeout(HELLO_WITHIN, first).await.ok()?;
    let offered = wire::offered_version(&first.ok()??.freeze()).ok()?;
    if let Some(offered) = offered
        && offered.major != wire::VERSION.major
    {
        let mut last = bytes::BytesMut::new();
        wire::refuse_version(offered, &mut last).ok()?;
        return Some(last);
    }
    let why = "this device is not let in; it has to be paired again";
    Some(over(Some(DetachReason::AuthenticationFailed), why))
}

fn refused(identity: &ConnectionIdentity, why: &str) {
    if let Some(from) = identity.peer.source_addr {
        audit::refused(Transport::of(identity.peer.transport), from, why);
    }
}

impl Home for Edge {
    fn env(&self) -> Arc<ServerEnv> {
        self.0.listening.env.clone()
    }

    fn workload_mtls_required(&self) -> bool {
        self.0.listening.needs_record()
    }

    fn record(&self, slot: RemoteListenerSlot) {
        self.has_listener(slot);
    }

    fn adopt(&self, listener: QuicListener) -> QuicListener {
        let replies = listener.replies();
        self.0.reached_at.borrow_mut().watch_quic_replies(replies);
        listener
            .with_tailnet_owner(self.0.listening.tailnet_owner)
            .with_satellites(self.0.ways.inbound())
    }

    fn comes_first(&self) -> IsBehind {
        (self.0.comes_first)()
    }

    fn stops(&self) -> &CancellationToken {
        &self.1
    }

    async fn accept<L: Incoming>(&self, listener: &L) -> Result<(), ServerError> {
        let accept = async {
            loop {
                match self.taken(async || listener.accept().await).await {
                    Ok((reader, writer, identity)) => {
                        tokio::task::spawn_local(self.clone().let_in(reader, writer, identity));
                    }
                    Err(error) if listener.accept_errors_are_fatal() => return error,
                    Err(error) => {
                        if !note_accept_error(listener, &error) {
                            // Out of descriptors, most likely. It passes.
                            tokio::time::sleep(TRIES_AGAIN).await;
                        }
                    }
                }
            }
        };
        tokio::select! {
            () = self.1.cancelled() => Ok(()),
            // Only a way that came to its end, as a relay's, and not an address.
            why = accept => Err(why.into()),
        }
    }
}

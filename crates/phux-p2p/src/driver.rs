//! The thread that an endpoint runs on.
//!
//! blood-p2p's endpoint takes what came in and says what has to go out. One
//! loop here waits for a command, a datagram, a relay or the clock, hands that
//! in, and then does all that it is told.

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;

use crate::ffi::{Core, Refused, Sent};
use crate::stream::{End, Shared, Stream, lock};
use crate::wire::{self, Record};
use crate::{Config, Error, Network, Relay};

/// Streams that were opened and that nobody has accepted yet.
pub(crate) const PENDING: usize = 64;

/// How often it looks whether this computer moved to another network.
const LOOK: Duration = Duration::from_secs(5);

/// How long a connection of somebody else may be here with no stream.
const UNUSED: Duration = Duration::from_secs(30);

/// How long the last words may take when the endpoint ends.
const LAST_WORDS: Duration = Duration::from_millis(250);

/// How long a connection that nobody has waits for the peer to get the rest.
const GOODBYE: Duration = Duration::from_secs(10);

/// The same when the endpoint is told to end, for somebody waits for that.
const END: Duration = Duration::from_secs(2);

/// The biggest datagram.
const DATAGRAM: usize = 65_535;

/// Datagrams read in a row before anything else has its turn.
const DATAGRAMS: usize = 64;

/// What the other threads ask for.
#[derive(Debug)]
pub(crate) enum Command {
    Dial {
        peer: [u8; 32],
        timeout: Duration,
        reply: oneshot::Sender<Result<Arc<Hold>, Error>>,
    },
    Open {
        hold: Arc<Hold>,
        reply: oneshot::Sender<Result<Stream, Error>>,
    },
    /// A stream has something for the driver.
    Touched((u64, u16)),
    /// The last one who used a connection let go of it.
    Released(u64),
    End {
        reply: oneshot::Sender<()>,
    },
}

/// The way that is in use.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Path {
    mode: u8,
    pub(crate) rtt: Option<Duration>,
}

impl Path {
    pub(crate) const fn is_direct(self) -> bool {
        // 0 is none and 1 is a relay; the others are IPv4, IPv6 and this network.
        self.mode > 1
    }
}

/// Keeps a connection open for as long as somebody has it.
#[derive(Debug)]
pub(crate) struct Hold {
    conn: u64,
    peer: [u8; 32],
    path: Arc<Mutex<Path>>,
    driver: mpsc::UnboundedSender<Command>,
}

impl Hold {
    pub(crate) const fn peer(&self) -> [u8; 32] {
        self.peer
    }
    pub(crate) fn path(&self) -> Path {
        *self.path.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let _ = self.driver.send(Command::Released(self.conn));
    }
}

/// A connection as the driver knows it.
struct Conn {
    peer: [u8; 32],
    dialed: bool,
    connected: bool,
    hold: Weak<Hold>,
    path: Arc<Mutex<Path>>,
    waiting: Vec<oneshot::Sender<Result<Arc<Hold>, Error>>>,
    unused: Instant,
    /// Nobody here has it any more since then. It ends once the peer has all.
    unheld: Option<Instant>,
}

/// What a relay's task has to say.
enum Heard {
    Open,
    Message(Message),
    Closed { code: u16, reason: String },
}

struct Driver {
    core: Core,
    epoch: Instant,
    config: Config,
    itself: mpsc::WeakUnboundedSender<Command>,
    opened: mpsc::Sender<Stream>,
    status: watch::Sender<Relay>,
    sockets: Sockets,
    relays: HashMap<u32, mpsc::UnboundedSender<Message>>,
    heard: mpsc::Sender<(u32, Heard)>,
    conns: HashMap<u64, Conn>,
    streams: HashMap<(u64, u16), Shared>,
    /// Streams whose bytes found no room.
    full: HashSet<(u64, u16)>,
}

type Commands = mpsc::UnboundedReceiver<Command>;

/// Runs until nobody has the endpoint any more, or it is told to end.
pub(crate) fn run(
    config: Config,
    commands: Commands,
    itself: mpsc::WeakUnboundedSender<Command>,
    opened: mpsc::Sender<Stream>,
    status: watch::Sender<Relay>,
    started: oneshot::Sender<Result<[u8; 32], Error>>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = started.send(Err(Error::Start(error.to_string())));
            return;
        }
    };
    runtime.block_on(async {
        let (heard, from_relays) = mpsc::channel(256);
        match Driver::start(config, itself, opened, status, heard).await {
            Ok((driver, id)) => {
                if started.send(Ok(id)).is_ok()
                    && let Err(error) = driver.drive(commands, from_relays).await
                {
                    tracing::error!(%error, "the endpoint ended");
                }
            }
            Err(error) => {
                let _ = started.send(Err(error));
            }
        }
    });
}

fn start_failed(error: impl std::fmt::Display) -> Error {
    Error::Start(error.to_string())
}

impl Driver {
    async fn start(
        config: Config,
        itself: mpsc::WeakUnboundedSender<Command>,
        opened: mpsc::Sender<Stream>,
        status: watch::Sender<Relay>,
        heard: mpsc::Sender<(u32, Heard)>,
    ) -> Result<(Self, [u8; 32]), Error> {
        let sockets = Sockets::bind(config.bind).await.map_err(start_failed)?;
        // An instant of 0 would read as never.
        let now = Instant::now();
        let epoch = now.checked_sub(Duration::from_secs(1)).unwrap_or(now);
        let mut settings = Vec::new();
        wire::put_setting(&mut settings, MANUAL_CREDIT, &[1]);
        wire::put_setting(&mut settings, ALLOW_INBOUND, &[config.accepts.into()]);
        let core =
            Core::new(&config.secret, &settings, wall(), since(epoch)).map_err(start_failed)?;
        let id = core.id().map_err(start_failed)?;
        let mut driver = Self {
            core,
            epoch,
            config,
            itself,
            opened,
            status,
            sockets,
            relays: HashMap::new(),
            heard,
            conns: HashMap::new(),
            streams: HashMap::new(),
            full: HashSet::new(),
        };
        driver.place().await.map_err(start_failed)?;
        let relays = wire::relay_list(&driver.config.relays)
            .ok_or_else(|| start_failed("a relay's address is too long"))?;
        let now = driver.now();
        driver.core.set_relays(&relays, now).map_err(start_failed)?;
        Ok((driver, id))
    }

    fn now(&self) -> u64 {
        since(self.epoch)
    }

    /// Say where this computer is now.
    async fn place(&mut self) -> Result<(), Refused> {
        let mut addrs = Vec::new();
        for addr in &self.sockets.places {
            wire::put_addr(&mut addrs, *addr);
        }
        let mut stun = Vec::new();
        if let Some(relay) = self.config.relays.first()
            && let Some(addr) = self.config.network.stun(relay).await
        {
            wire::put_addr(&mut stun, addr);
        }
        let now = self.now();
        self.core.set_local(&addrs, &stun, now)
    }

    async fn drive(
        mut self,
        mut commands: Commands,
        mut from_relays: mpsc::Receiver<(u32, Heard)>,
    ) -> Result<(), Refused> {
        let mut look = tokio::time::interval(LOOK);
        look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut buffer = vec![0_u8; DATAGRAM];
        // Until when it may take to end, and who waits for that.
        let mut ending: Option<(tokio::time::Instant, Option<oneshot::Sender<()>>)> = None;
        loop {
            self.pump().await?;
            if let Some((until, _)) = &ending
                && (self.conns.is_empty() || *until <= tokio::time::Instant::now())
            {
                self.end().await?;
                if let Some((_, Some(reply))) = ending {
                    let _ = reply.send(());
                }
                return Ok(());
            }
            let wake = self
                .core
                .deadline()
                .map(|at| tokio::time::Instant::from_std(self.epoch + Duration::from_nanos(at)));
            tokio::select! {
                command = commands.recv(), if ending.is_none() => match command {
                    Some(Command::End { reply }) => {
                        self.let_go();
                        ending = Some((tokio::time::Instant::now() + END, Some(reply)));
                    }
                    Some(command) => self.command(command)?,
                    None => {
                        self.let_go();
                        ending = Some((tokio::time::Instant::now() + GOODBYE, None));
                    }
                },
                () = at(ending.as_ref().map(|(until, _)| *until)) => {}
                Some((relay, said)) = from_relays.recv() => self.heard(relay, said)?,
                came = self.sockets.recv(&mut buffer) => self.datagrams(came, &mut buffer)?,
                () = at(wake) => {
                    let now = self.now();
                    self.core.tick(now)?;
                }
                _ = look.tick() => self.look().await?,
            }
        }
    }

    /// Hands in one datagram and those right behind it.
    fn datagrams(&mut self, first: Came, buffer: &mut [u8]) -> Result<(), Refused> {
        let mut next = Some(first);
        for _ in 0..DATAGRAMS {
            let Some((from, len)) = next else { break };
            let mut addr = Vec::with_capacity(19);
            wire::put_addr(&mut addr, from);
            let now = self.now();
            self.core.on_udp(&addr, &buffer[..len], now)?;
            next = self.sockets.try_recv(buffer);
        }
        Ok(())
    }

    fn command(&mut self, command: Command) -> Result<(), Refused> {
        match command {
            Command::Dial {
                peer,
                timeout,
                reply,
            } => self.dial(peer, timeout, reply)?,
            Command::Open { hold, reply } => {
                let _ = reply.send(self.open(&hold)?);
            }
            Command::Touched(key) => self.touched(key)?,
            Command::Released(conn) => {
                if let Some(conn) = self.conns.get_mut(&conn)
                    && conn.dialed
                    && conn.hold.strong_count() == 0
                {
                    conn.unheld.get_or_insert_with(Instant::now);
                }
            }
            Command::End { .. } => {}
        }
        Ok(())
    }

    fn dial(
        &mut self,
        peer: [u8; 32],
        timeout: Duration,
        reply: oneshot::Sender<Result<Arc<Hold>, Error>>,
    ) -> Result<(), Refused> {
        // 0 would be blood-p2p's own timeout.
        let millis = u64::try_from(timeout.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let now = self.now();
        let dialed = self
            .core
            .connect(&peer, &self.config.protocol, millis, wall(), now);
        let (id, connected) = match dialed {
            Ok(dialed) => dialed,
            Err(trapped @ Refused::Trapped(_)) => return Err(trapped),
            Err(error) => {
                tracing::debug!(%error, "a dial was refused");
                let _ = reply.send(Err(Error::Unreachable));
                return Ok(());
            }
        };
        let conn = self
            .conns
            .entry(id)
            .or_insert_with(|| Conn::new(peer, true));
        // One that the other side dialed is as good, but now it is held here too.
        conn.dialed = true;
        conn.unheld = None;
        conn.connected |= connected;
        if !conn.connected {
            conn.waiting.push(reply);
        } else if let Some(hold) = held(id, conn, &self.itself) {
            let _ = reply.send(Ok(hold));
        }
        Ok(())
    }

    /// Ends the connections that nobody has, once the peer has all that was
    /// written. blood-p2p's own goodbye does not reach a peer that keeps its side
    /// open: that one takes the next dial for this connection, and the new streams
    /// for old ones. So this ends it in the way that a peer hears of.
    fn leave(&mut self) -> Result<(), Refused> {
        let mut ends = Vec::new();
        for (id, conn) in &self.conns {
            let Some(since) = conn.unheld else { continue };
            let busy = self.full.iter().any(|key| key.0 == *id) || self.core.unconfirmed(*id)? > 0;
            if !busy || since.elapsed() > GOODBYE {
                ends.push(*id);
            }
        }
        for id in ends {
            let now = self.now();
            self.core.disconnect(id, now)?;
        }
        Ok(())
    }

    fn open(&mut self, hold: &Arc<Hold>) -> Result<Result<Stream, Error>, Refused> {
        if !self.conns.contains_key(&hold.conn) {
            return Ok(Err(Error::Ended));
        }
        match self.core.open(hold.conn) {
            Ok(stream) => Ok(self
                .stream((hold.conn, stream), Arc::clone(hold))
                .ok_or(Error::Ended)),
            Err(trapped @ Refused::Trapped(_)) => Err(trapped),
            Err(Refused::Code { .. }) => Ok(Err(Error::Ended)),
        }
    }

    fn stream(&mut self, key: (u64, u16), hold: Arc<Hold>) -> Option<Stream> {
        let driver = self.itself.upgrade()?;
        let state = Shared::default();
        self.streams.insert(key, Arc::clone(&state));
        Some(Stream::new(state, key, driver, hold))
    }

    /// Does what a stream's owner wants of it.
    fn touched(&mut self, key: (u64, u16)) -> Result<(), Refused> {
        let Some(shared) = self.streams.get(&key).map(Arc::clone) else {
            return Ok(());
        };
        let (conn, stream) = key;
        let now = self.now();
        let mut state = lock(&shared);
        state.seen();
        if let Some(code) = state.reset {
            self.streams.remove(&key);
            return self.core.reset(conn, stream, code, now);
        }
        let read = std::mem::take(&mut state.read);
        if read > 0 {
            self.core.credit(conn, stream, read, now)?;
        }
        while let Some(frame) = state.outgoing.front() {
            match self.core.send(conn, stream, frame, now) {
                Ok(Sent::Taken) => {
                    state.waiting -= frame.len();
                    state.outgoing.pop_front();
                }
                Ok(Sent::Later) => {
                    self.full.insert(key);
                    break;
                }
                Err(trapped @ Refused::Trapped(_)) => return Err(trapped),
                Err(Refused::Code { .. }) => state.ended(End::Lost),
            }
        }
        state.wake_writer();
        if state.finish && state.outgoing.is_empty() {
            self.core.finish(conn, stream, now)?;
            if state.dropped && state.end.is_some() {
                self.streams.remove(&key);
            }
        }
        Ok(())
    }

    /// Does all that the endpoint asks for.
    async fn pump(&mut self) -> Result<(), Refused> {
        for key in std::mem::take(&mut self.full) {
            self.touched(key)?;
        }
        self.leave()?;
        loop {
            // What it says is of use only once the endpoint is free again.
            let said = self.core.poll()?.to_vec();
            if said.is_empty() {
                return Ok(());
            }
            for record in wire::records(&said) {
                match record {
                    Some(Record::Udp { to, data }) => self.sockets.send(to, data).await,
                    Some(record) => self.record(record)?,
                    None => tracing::error!("blood-p2p said something that can't be read"),
                }
            }
        }
    }

    fn record(&mut self, record: Record<'_>) -> Result<(), Refused> {
        match record {
            Record::RelayDial { relay, url } => self.dial_relay(relay, url),
            Record::RelayText { relay, text } => self.to_relay(relay, Message::text(text)),
            Record::RelayBytes { relay, data } => {
                self.to_relay(relay, Message::binary(Bytes::copy_from_slice(data)));
            }
            // Its task ends with the sender.
            Record::RelayClose { relay } => drop(self.relays.remove(&relay)),
            Record::RelayStatus { state, error, url } => self.relay_status(state, error, url),
            Record::Connected {
                conn,
                peer,
                mode,
                dialed,
                protocol,
            } => {
                return self.connected(conn, peer, mode, dialed, protocol);
            }
            Record::Disconnected {
                conn,
                reason,
                timed_out,
            } => {
                self.disconnected(conn, reason, timed_out);
            }
            Record::Path { conn, mode, rtt_ms } => self.path(conn, mode, Some(rtt_ms)),
            Record::Opened { conn, stream } => return self.opened((conn, stream)),
            Record::Data { conn, stream, data } => return self.data((conn, stream), data),
            Record::Finished { conn, stream } => self.ended((conn, stream), End::Finished),
            Record::Reset { conn, stream, code } => self.ended((conn, stream), End::Reset(code)),
            Record::Udp { .. } | Record::Other => {}
        }
        Ok(())
    }

    fn connected(
        &mut self,
        id: u64,
        peer: [u8; 32],
        mode: u8,
        dialed: bool,
        protocol: &str,
    ) -> Result<(), Refused> {
        if protocol != self.config.protocol {
            let now = self.now();
            return self.core.disconnect(id, now);
        }
        let conn = self
            .conns
            .entry(id)
            .or_insert_with(|| Conn::new(peer, dialed));
        conn.connected = true;
        for reply in std::mem::take(&mut conn.waiting) {
            if let Some(hold) = held(id, conn, &self.itself) {
                let _ = reply.send(Ok(hold));
            }
        }
        self.path(id, mode, None);
        Ok(())
    }

    fn disconnected(&mut self, id: u64, reason: u8, timed_out: bool) {
        self.streams.retain(|key, state| {
            if key.0 == id {
                lock(state).ended(End::Lost);
            }
            key.0 != id
        });
        self.full.retain(|key| key.0 != id);
        let Some(conn) = self.conns.remove(&id) else {
            return;
        };
        tracing::debug!(reason, timed_out, "a connection ended");
        let error = if reason == IDENTITY_MISMATCH {
            Error::WrongPeer
        } else {
            Error::Unreachable
        };
        for reply in conn.waiting {
            let _ = reply.send(Err(error.clone()));
        }
    }

    fn path(&self, id: u64, mode: u8, rtt_ms: Option<u64>) {
        if let Some(conn) = self.conns.get(&id) {
            let mut path = conn.path.lock().unwrap_or_else(PoisonError::into_inner);
            path.mode = mode;
            path.rtt = rtt_ms.map(Duration::from_millis).or(path.rtt);
        }
    }

    /// Somebody else opened a stream.
    fn opened(&mut self, key: (u64, u16)) -> Result<(), Refused> {
        if self.streams.contains_key(&key) {
            return Ok(());
        }
        let itself = self.itself.clone();
        let hold = self
            .conns
            .get_mut(&key.0)
            .and_then(|conn| held(key.0, conn, &itself));
        let free = self.config.accepts.then(|| self.opened.clone());
        if let Some(hold) = hold
            && let Some(free) = free
            && let Ok(place) = free.try_reserve()
            && let Some(stream) = self.stream(key, hold)
        {
            place.send(stream);
            return Ok(());
        }
        let now = self.now();
        self.core.reset(key.0, key.1, BUSY, now)
    }

    fn data(&mut self, key: (u64, u16), data: &[u8]) -> Result<(), Refused> {
        let Some(shared) = self.streams.get(&key) else {
            return Ok(());
        };
        if lock(shared).came(data) {
            return Ok(());
        }
        let now = self.now();
        self.core.credit(key.0, key.1, data.len() as u64, now)
    }

    fn ended(&mut self, key: (u64, u16), end: End) {
        let Some(shared) = self.streams.get(&key).map(Arc::clone) else {
            return;
        };
        let mut state = lock(&shared);
        state.ended(end);
        if end != End::Finished || (state.dropped && state.outgoing.is_empty()) {
            self.streams.remove(&key);
            self.full.remove(&key);
        }
    }

    fn relay_status(&self, state: u8, error: u8, url: &str) {
        tracing::debug!(state, error, url, "a relay");
        self.status.send_replace(match state {
            AUTHED => Relay::Ready(url.to_owned()),
            FATAL => Relay::Refused(url.to_owned()),
            _ => Relay::Away,
        });
    }

    fn dial_relay(&mut self, relay: u32, url: &str) {
        let (to, sends) = mpsc::unbounded_channel();
        self.relays.insert(relay, to);
        let network = Arc::clone(&self.config.network);
        tokio::spawn(relay_task(
            network,
            url.to_owned(),
            relay,
            sends,
            self.heard.clone(),
        ));
    }

    fn to_relay(&self, relay: u32, message: Message) {
        if let Some(to) = self.relays.get(&relay) {
            let _ = to.send(message);
        }
    }

    fn heard(&mut self, relay: u32, heard: Heard) -> Result<(), Refused> {
        let now = self.now();
        match heard {
            Heard::Open => self.core.on_relay_open(relay, now),
            Heard::Message(Message::Text(text)) => {
                self.core.on_relay_text(relay, text.as_bytes(), now)
            }
            Heard::Message(Message::Binary(data)) => self.core.on_relay_bytes(relay, &data, now),
            Heard::Message(_) => Ok(()),
            Heard::Closed { code, reason } => {
                self.relays.remove(&relay);
                self.core.on_relay_closed(relay, code, &reason, now)
            }
        }
    }

    /// Looks whether this computer moved, and for connections of no use.
    async fn look(&mut self) -> Result<(), Refused> {
        if self.sockets.moved() {
            self.place().await?;
            let now = self.now();
            self.core.moved(now)?;
        }
        let used: HashSet<u64> = self.streams.keys().map(|key| key.0).collect();
        let (now, mut ends) = (Instant::now(), Vec::new());
        for (id, conn) in &mut self.conns {
            if conn.dialed || used.contains(id) {
                conn.unused = now;
            } else if now.duration_since(conn.unused) > UNUSED {
                ends.push(*id);
            }
        }
        for id in ends {
            let now = self.now();
            self.core.disconnect(id, now)?;
        }
        Ok(())
    }

    /// Lets go of every connection. Each ends once its peer has all.
    fn let_go(&mut self) {
        let now = Instant::now();
        for conn in self.conns.values_mut() {
            conn.unheld.get_or_insert(now);
        }
    }

    /// Ends what is still there, and lets the relays' tasks send what they have.
    async fn end(&mut self) -> Result<(), Refused> {
        for id in std::mem::take(&mut self.conns).into_keys() {
            let now = self.now();
            self.core.disconnect(id, now)?;
        }
        self.pump().await?;
        // Each task ends with its sender.
        self.relays.clear();
        tokio::time::sleep(LAST_WORDS).await;
        Ok(())
    }
}

impl Conn {
    fn new(peer: [u8; 32], dialed: bool) -> Self {
        Self {
            peer,
            dialed,
            connected: false,
            hold: Weak::new(),
            path: Arc::default(),
            waiting: Vec::new(),
            unused: Instant::now(),
            unheld: None,
        }
    }
}

/// The hold that all users of a connection share.
fn held(
    id: u64,
    conn: &mut Conn,
    itself: &mpsc::WeakUnboundedSender<Command>,
) -> Option<Arc<Hold>> {
    if let Some(hold) = conn.hold.upgrade() {
        return Some(hold);
    }
    let hold = Arc::new(Hold {
        conn: id,
        peer: conn.peer,
        path: Arc::clone(&conn.path),
        driver: itself.upgrade()?,
    });
    conn.hold = Arc::downgrade(&hold);
    Some(hold)
}

/// Settings of blood-p2p's endpoint (`BP_CFG_*`, `BP_EP_CFG_*`).
const MANUAL_CREDIT: u8 = 18;
const ALLOW_INBOUND: u8 = 107;
/// `BP_EP_RELAY_AUTHED` and `BP_EP_RELAY_FATAL`.
const AUTHED: u8 = 2;
const FATAL: u8 = 4;
/// `CloseReason.IdentityMismatch`.
const IDENTITY_MISMATCH: u8 = 7;
/// What a stream is reset with when nobody takes it.
const BUSY: u16 = u16::MAX;

fn since(epoch: Instant) -> u64 {
    u64::try_from(epoch.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

fn wall() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

async fn at(wake: Option<tokio::time::Instant>) {
    match wake {
        Some(wake) => tokio::time::sleep_until(wake).await,
        None => std::future::pending().await,
    }
}

async fn relay_task(
    network: Arc<dyn Network>,
    url: String,
    relay: u32,
    mut sends: mpsc::UnboundedReceiver<Message>,
    heard: mpsc::Sender<(u32, Heard)>,
) {
    let closed = |code, reason: String| Heard::Closed { code, reason };
    let socket = match network.relay(&url).await {
        Ok(socket) => socket,
        Err(error) => {
            tracing::debug!(%error, url, "a relay was not reached");
            let _ = heard.send((relay, closed(1006, String::new()))).await;
            return;
        }
    };
    if heard.send((relay, Heard::Open)).await.is_err() {
        return;
    }
    let (mut to, mut from) = socket.split();
    let last = loop {
        tokio::select! {
            message = sends.recv() => {
                let Some(message) = message else {
                    let _ = to.close().await;
                    return;
                };
                if let Err(error) = to.send(message).await {
                    break closed(1006, error.to_string());
                }
            }
            message = from.next() => match message {
                Some(Ok(Message::Close(frame))) => break frame.map_or_else(
                    || closed(1005, String::new()),
                    |frame| closed(frame.code.into(), frame.reason.to_string()),
                ),
                Some(Ok(message)) => {
                    if heard.send((relay, Heard::Message(message))).await.is_err() {
                        return;
                    }
                }
                Some(Err(error)) => break closed(1006, error.to_string()),
                None => break closed(1006, String::new()),
            },
        }
    };
    let _ = heard.send((relay, last)).await;
}

/// Who a datagram is from, and its length.
type Came = (SocketAddr, usize);

/// The sockets for datagrams, and where others on this network reach them.
struct Sockets {
    bound: Option<SocketAddr>,
    v4: Option<UdpSocket>,
    v6: Option<UdpSocket>,
    places: Vec<SocketAddr>,
}

impl Sockets {
    async fn bind(bound: Option<SocketAddr>) -> io::Result<Self> {
        let (v4, v6) = match bound {
            Some(addr) => {
                let socket = UdpSocket::bind(addr).await?;
                if addr.is_ipv4() {
                    (Some(socket), None)
                } else {
                    (None, Some(socket))
                }
            }
            None => (
                Some(UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?),
                // Some computers have no IPv6 at all.
                UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).await.ok(),
            ),
        };
        let mut sockets = Self {
            bound,
            v4,
            v6,
            places: Vec::new(),
        };
        sockets.moved();
        Ok(sockets)
    }

    /// Looks where this computer is, and whether that is somewhere else.
    fn moved(&mut self) -> bool {
        let here = |socket: &Option<UdpSocket>, far: IpAddr| {
            let local = socket.as_ref()?.local_addr().ok()?;
            let ip = if local.ip().is_unspecified() {
                way_out(far)?
            } else {
                local.ip()
            };
            Some(SocketAddr::new(ip, local.port()))
        };
        // Addresses for documentation: nothing is sent to them.
        let v4 = here(&self.v4, Ipv4Addr::new(192, 0, 2, 1).into());
        let v6 = here(
            &self.v6,
            Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into(),
        );
        let places: Vec<_> = v4.into_iter().chain(v6).collect();
        let moved = places != self.places;
        self.places = places;
        moved && self.bound.is_none()
    }

    async fn recv(&self, buffer: &mut [u8]) -> Came {
        loop {
            tokio::select! {
                () = readable(self.v4.as_ref()) => {}
                () = readable(self.v6.as_ref()) => {}
            }
            if let Some(came) = self.try_recv(buffer) {
                return came;
            }
        }
    }

    fn try_recv(&self, buffer: &mut [u8]) -> Option<Came> {
        [&self.v4, &self.v6]
            .into_iter()
            .flatten()
            .find_map(|socket| {
                let (len, from) = socket.try_recv_from(buffer).ok()?;
                Some((from, len))
            })
    }

    /// Sends, or loses it as a network would: the endpoint sends again.
    async fn send(&self, to: SocketAddr, data: &[u8]) {
        let socket = if to.is_ipv4() { &self.v4 } else { &self.v6 };
        if let Some(socket) = socket
            && let Err(error) = socket.send_to(data, to).await
        {
            tracing::trace!(%error, %to, "a datagram was not sent");
        }
    }
}

async fn readable(socket: Option<&UdpSocket>) {
    match socket {
        Some(socket) => drop(socket.readable().await),
        None => std::future::pending().await,
    }
}

/// The address that this computer would reach `far` from. Sends nothing.
fn way_out(far: IpAddr) -> Option<IpAddr> {
    let any: IpAddr = if far.is_ipv4() {
        Ipv4Addr::UNSPECIFIED.into()
    } else {
        Ipv6Addr::UNSPECIFIED.into()
    };
    let socket = std::net::UdpSocket::bind((any, 0)).ok()?;
    socket.connect((far, 9)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

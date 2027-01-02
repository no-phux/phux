//! The thread that an endpoint runs on.
//!
//! blood-p2p's endpoint takes what came in and says what has to go out. One
//! loop here waits for a command, a datagram, a relay or the clock, hands that
//! in, and then does all that it is told.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;

use crate::ffi::{Core, Refused};
use crate::stream::{End, Shared, Stream};
use crate::wire::{self, Record};
use crate::{Config, Error, Relay};

mod conns;
mod relay;
mod sockets;
mod streams;

use conns::Conn;
pub(crate) use conns::Hold;
use relay::Heard;
use sockets::{Came, Sockets};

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

/// Settings of blood-p2p's endpoint (`BP_CFG_*`, `BP_EP_CFG_*`).
const MANUAL_CREDIT: u8 = 18;
const ALLOW_INBOUND: u8 = 107;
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

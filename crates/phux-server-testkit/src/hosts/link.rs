//! [`Link`]: a loopback connection between two hosts that a test can hurt.

use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

/// One end of a TCP connection to another host, which passes everything on
/// until it is told otherwise. It knows bytes and no protocol.
pub struct Link {
    addr: SocketAddr,
    state: watch::Sender<State>,
    counts: watch::Sender<Counts>,
    accept: JoinHandle<()>,
}

#[derive(Debug, Clone, Copy)]
struct State {
    /// Where it leads. `None`: nowhere, and whoever dials is hung up on.
    to: Option<SocketAddr>,
    cut: bool,
    /// What is connected ends when this rises.
    severed: u64,
    delay: Duration,
    /// What the dialed host says is lost.
    mute: bool,
}

/// What it has done so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Counts {
    connected: usize,
    lost: usize,
}

impl Link {
    /// A link that leads nowhere yet.
    pub async fn open() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await;
        let listener = listener.unwrap_or_else(|why| panic!("no port for a link: {why}"));
        let addr = listener.local_addr();
        let addr = addr.unwrap_or_else(|why| panic!("a link without an address: {why}"));
        let (state, _) = watch::channel(State {
            to: None,
            cut: false,
            severed: 0,
            delay: Duration::ZERO,
            mute: false,
        });
        let (counts, _) = watch::channel(Counts::default());
        let accept = tokio::task::spawn_local(accept(listener, state.clone(), counts.clone()));
        Self {
            addr,
            state,
            counts,
            accept,
        }
    }

    /// A link to a host that runs.
    pub async fn to(host: SocketAddr) -> Self {
        let link = Self::open().await;
        link.lead_to(Some(host));
        link
    }

    /// What the dialing host connects to.
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// End what is connected and refuse whoever dials, until
    /// [`Self::restore`].
    pub fn cut(&self) {
        self.sever(|state| state.cut = true);
    }

    /// Carry connections again. Replies come through again too.
    pub fn restore(&self) {
        self.sever(|state| {
            state.cut = false;
            state.mute = false;
        });
    }

    /// End what is connected and carry the next connection at once, as a
    /// network that came back does.
    pub fn flap(&self) {
        self.sever(|state| state.mute = false);
    }

    /// End what is connected, and lead to another host from now on.
    pub fn move_to(&self, host: SocketAddr) {
        self.lead_to(Some(host));
    }

    pub(super) fn lead_to(&self, host: Option<SocketAddr>) {
        self.sever(|state| state.to = host);
    }

    /// Hold back everything for this long, both ways and in order. What is
    /// under way already is not held back again.
    pub fn delay(&self, by: Duration) {
        self.state.send_modify(|state| state.delay = by);
    }

    /// Lose everything the dialed host says from now on, while it still hears
    /// what is said to it: its answers are lost, and what was asked was done.
    ///
    /// A connection that lost something never works again. Use
    /// [`Self::flap`], [`Self::cut`] and [`Self::restore`], or
    /// [`Self::move_to`] to go on.
    pub fn lose_replies(&self) {
        self.state.send_modify(|state| state.mute = true);
    }

    /// Wait until [`Self::lose_replies`] has lost something.
    ///
    /// Anything counts, a heartbeat or a pane's output too. To lose the answer
    /// to a request, check on the host that it was done before the link goes
    /// on.
    pub async fn reply_lost(&self) {
        self.counted(|counts| counts.lost > 0).await;
    }

    /// How many connections it has carried.
    pub fn connections(&self) -> usize {
        self.counts.borrow().connected
    }

    /// Wait until it has carried this many connections.
    pub async fn connected(&self, times: usize) {
        self.counted(|counts| counts.connected >= times).await;
    }

    async fn counted(&self, enough: impl FnMut(&Counts) -> bool) {
        let mut counts = self.counts.subscribe();
        let waited = tokio::time::timeout(crate::WIRE_RECV_TIMEOUT, counts.wait_for(enough));
        let counts = waited.await.map(|counts| counts.map(|counts| *counts));
        assert!(matches!(counts, Ok(Ok(_))), "the link saw too little");
    }

    fn sever(&self, change: impl FnOnce(&mut State)) {
        self.counts.send_modify(|counts| counts.lost = 0);
        self.state.send_modify(|state| {
            change(state);
            state.severed += 1;
        });
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.cut();
        self.accept.abort();
    }
}

async fn accept(listener: TcpListener, state: watch::Sender<State>, counts: watch::Sender<Counts>) {
    while let Ok((near, _)) = listener.accept().await {
        let mut state = state.subscribe();
        let now = *state.borrow_and_update();
        let Some(to) = now.to.filter(|_| !now.cut) else {
            continue;
        };
        let counts = counts.clone();
        tokio::task::spawn_local(async move {
            let mut severed = state.clone();
            let severed = severed.wait_for(|state| state.severed != now.severed);
            // Severed first: nothing more gets through once that was said.
            tokio::select! {
                biased;
                _ = severed => {}
                () = carry(near, to, &state, &counts) => {}
            }
        });
    }
}

async fn carry(
    near: TcpStream,
    to: SocketAddr,
    state: &watch::Receiver<State>,
    counts: &watch::Sender<Counts>,
) {
    let Ok(far) = TcpStream::connect(to).await else {
        return;
    };
    counts.send_modify(|counts| counts.connected += 1);
    let (near_says, near_hears) = near.into_split();
    let (far_says, far_hears) = far.into_split();
    let asked = pass_on(near_says, far_hears, state, None);
    let answered = pass_on(far_says, near_hears, state, Some(counts));
    tokio::join!(asked, answered);
}

/// Pass on what is read, each piece when it is due. `lost` counts what is
/// thrown away instead, for the way back.
async fn pass_on(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    state: &watch::Receiver<State>,
    lost: Option<&watch::Sender<Counts>>,
) {
    let (send, mut due) = mpsc::channel::<(Instant, Vec<u8>)>(64);
    let read = async move {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(count @ 1..) = from.read(&mut buffer).await {
            let now = *state.borrow();
            if let Some(counts) = lost.filter(|_| now.mute) {
                counts.send_modify(|counts| counts.lost += count);
                continue;
            }
            let piece = (Instant::now() + now.delay, buffer[..count].to_vec());
            if send.send(piece).await.is_err() {
                break;
            }
        }
    };
    let write = async move {
        // One after another, so a shorter delay never overtakes.
        while let Some((at, piece)) = due.recv().await {
            sleep_until(at).await;
            if to.write_all(&piece).await.is_err() {
                return;
            }
        }
        let _ = to.shutdown().await;
    };
    tokio::join!(read, write);
}

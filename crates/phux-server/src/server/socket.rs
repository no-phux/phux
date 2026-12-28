//! Connections: bytes in, bytes out, and nothing of what they mean.

use std::io;
use std::rc::Rc;
use std::time::Duration;

use bytes::BytesMut;
use phux_protocol::kinds::Verb;
use phux_protocol::policy::PeerIdentity;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{FromClient, Hello, To};
use phux_protocol::v2::server::{Detached, HelloOk};
use phux_protocol::wire::frame::{DetachReason, MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN};
use phux_protocol::wire::framing::split_frame_bounded;
use tokio::io::AsyncReadExt as _;
use tokio::net::unix::OwnedReadHalf;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::again::is_the_owner;
use super::audited::record_connection;
use super::client::{Client, Out, Written};
use super::door;
use super::host::Host;
use super::listeners::{self, Guests, SEATS, Visit, Who};
use super::rights::{On, Rights};
use super::same;
use super::shown::Drawn;
use super::way::{self, Ways};
use super::within;
use crate::auth::ConnectionIdentity;
use crate::policy::WatchedConnection;
use crate::runtime::note_accept_error;
use crate::transport::{FrameReader, FrameWriter, Incoming, UdsWriter, peer_identity_from_uds};

/// Most bytes of a picture in one message.
const CHUNK_BYTES: u32 = 256 * 1024;

/// Fewest a client may ask for: less is a mistake, and makes a picture
/// thousands of messages.
const LEAST_CHUNK: u32 = 1024;

/// How long a new connection may take to say hello.
pub(super) const HELLO_WITHIN: Duration = Duration::from_secs(10);

/// How long to wait when no connection can be taken.
pub(super) const TRIES_AGAIN: Duration = Duration::from_millis(100);

/// How long a client gets to read the last that is said to it.
pub(super) const LAST_WITHIN: Duration = Duration::from_secs(2);

/// Longest name of a client that is passed on to others.
const NAME_CHARS: usize = 128;

/// Where a connection comes to.
#[derive(Clone)]
pub(super) struct Entry {
    pub(super) host: Host,
    pub(super) guests: Rc<Guests>,
    pub(super) ways: Rc<Ways>,
    /// `false` while the next server process is about to take over: who comes
    /// then waits, and is let in by whichever of the two goes on.
    pub(super) is_open: watch::Receiver<bool>,
}

impl Entry {
    /// What `accept` gives while the entry is open.
    pub(super) async fn taken<T>(&self, accept: impl AsyncFn() -> T) -> T {
        let mut is_open = self.is_open.clone();
        loop {
            drop(is_open.wait_for(|is_open| *is_open).await);
            tokio::select! {
                biased;
                Ok(_) = is_open.wait_for(|is_open| !*is_open) => {}
                taken = accept() => return taken,
            }
        }
    }
}

/// Who is at the other end, as the kernel says it. `None` for another user, who
/// is not let in.
pub(super) fn own_peer(stream: &UnixStream) -> Option<ConnectionIdentity> {
    let peer = peer_identity_from_uds(stream);
    if let Err(error) = &peer
        && has_left(error)
    {
        // Such as `phux server --ensure`, which only looks whether we answer.
        tracing::debug!("a peer left before it was taken");
        return None;
    }
    let own = peer
        .ok()
        .filter(|peer| is_of(peer, nix::unistd::geteuid().as_raw()));
    if own.is_none() {
        tracing::warn!("someone else tried to connect");
    }
    own.map(ConnectionIdentity::from)
}

/// macOS doesn't say who was at the other end once they hung up.
fn has_left(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotConnected
}

const fn is_of(peer: &PeerIdentity, user: u32) -> bool {
    peer.uid == user
}

/// Take connections of this user until the task is stopped.
pub(super) async fn accept(entry: Entry, listener: Rc<UnixListener>) {
    loop {
        match entry.taken(async || listener.accept().await).await {
            Ok((stream, _)) => {
                if let Some(identity) = own_peer(&stream) {
                    tokio::task::spawn_local(serve(entry.clone(), identity, stream));
                }
            }
            Err(error) => {
                // Out of descriptors, most likely. It passes.
                tracing::warn!(%error, "a connection was not taken");
                tokio::time::sleep(TRIES_AGAIN).await;
            }
        }
    }
}

/// Take connections of others until the task is stopped, or that way in is no
/// more.
pub(super) async fn accept_outside<L: Incoming>(entry: &Entry, listener: &L) -> io::Error {
    loop {
        match entry.taken(async || listener.accept().await).await {
            Ok((reader, writer, identity)) => {
                let deadline = Instant::now() + HELLO_WITHIN;
                let client = serve_client(entry.clone(), identity, reader, writer, deadline);
                tokio::task::spawn_local(client);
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
}

/// What the system may hold for a client that is slow, of which it takes twice
/// that. A letter can't go before what is in there. Linux would hold 208 KiB,
/// and macOS has 8.
#[cfg(target_os = "linux")]
const SENDS: usize = 32 * 1024;

/// Reads whole messages off the socket.
pub(super) struct Reader {
    from: OwnedReadHalf,
    bytes: BytesMut,
}

impl Reader {
    /// The first byte, which says which protocol this connection speaks.
    async fn first(&mut self) -> io::Result<Option<u8>> {
        while self.bytes.is_empty() {
            if self.from.read_buf(&mut self.bytes).await? == 0 {
                return Ok(None);
            }
        }
        Ok(self.bytes.first().copied())
    }

    pub(super) fn into_parts(self) -> (OwnedReadHalf, BytesMut) {
        (self.from, self.bytes)
    }
}

impl FrameReader for Reader {
    fn close(&self) {
        // Elsewhere it would throw away what is here.
        #[cfg(target_os = "linux")]
        if let Err(error) = rustix::net::shutdown(self.from.as_ref(), rustix::net::Shutdown::Read) {
            tracing::debug!(%error, "a client is gone already");
        }
    }

    async fn drain(&mut self) {
        loop {
            self.bytes.clear();
            if !matches!(self.from.read_buf(&mut self.bytes).await, Ok(1..)) {
                return;
            }
        }
    }

    /// The next one, or `None` at the end. Nothing is lost when this is
    /// dropped.
    async fn read_frame_capped(&mut self, most: u32) -> io::Result<Option<BytesMut>> {
        loop {
            let frame = split_frame_bounded(&mut self.bytes, most);
            if let Some(frame) = frame.map_err(io::Error::other)? {
                return Ok(Some(frame));
            }
            if self.from.read_buf(&mut self.bytes).await? == 0 {
                return Ok(None);
            }
        }
    }
}

pub(super) async fn serve(entry: Entry, identity: ConnectionIdentity, stream: UnixStream) {
    let (from, to) = stream.into_split();
    let mut reader = Reader {
        from,
        bytes: BytesMut::new(),
    };
    let deadline = Instant::now() + HELLO_WITHIN;
    let first = tokio::time::timeout_at(deadline, reader.first()).await;
    let Ok(Ok(Some(first))) = first else {
        return;
    };
    if first == b'{' {
        let host = entry.host;
        let pid = listeners::pid_of(&identity).unwrap_or(0);
        if host.with(|server, _| server.take_door()) {
            door::serve(host.clone(), reader, to, deadline, pid).await;
            host.with(|server, _| server.leave_door());
        } else {
            door::full(to).await;
        }
        return;
    }
    #[cfg(target_os = "linux")]
    if let Err(error) = rustix::net::sockopt::set_socket_send_buffer_size(to.as_ref(), SENDS) {
        tracing::debug!(%error, "a client's letters may wait longer");
    }
    serve_client(entry, identity, reader, UdsWriter::from(to), deadline).await;
}

async fn serve_client<R: FrameReader, W: FrameWriter + 'static>(
    entry: Entry,
    identity: ConnectionIdentity,
    mut reader: R,
    to: W,
    deadline: Instant,
) {
    let Entry {
        host, guests, ways, ..
    } = entry;
    let Some(_seat) = guests.seat(&identity, SEATS) else {
        listeners::refused(&identity, "connections");
        // A few more hear why, and the rest nothing.
        let Some(_seat) = guests.seat(&identity, SEATS + 4) else {
            return;
        };
        let last = over(None, "too many connections of one device");
        return say_last(to, &mut reader, last).await;
    };
    let first = tokio::time::timeout_at(deadline, greet(&mut reader)).await;
    let first = match first {
        Ok(Ok(Some(first))) => first,
        Ok(Err(last)) => return say_last(to, &mut reader, last).await,
        Ok(Ok(None)) | Err(_) => return,
    };
    let Some(who) = guests.who(&host, &identity).await else {
        listeners::refused(&identity, "record");
        let why = "this device is not let in; it has to be paired again";
        let last = over(Some(DetachReason::AuthenticationFailed), why);
        return say_last(to, &mut reader, last).await;
    };
    let hello = match first {
        First::Hello(hello) => hello,
        First::To(ask) => return way::carry(&host, ways, &identity, who, ask, reader, to).await,
    };
    let (out, written) = Out::new();
    let id = host.with(|server, _| server.join(&hello, who, out.clone()));
    let visit = Visit::begins(id, &identity);
    let mut writer = tokio::task::spawn_local(write(host.clone(), id, to, written));
    let last = tokio::select! {
        last = listen(&host, id, &mut reader, &out) => last,
        () = out.is_over() => None,
        // It can't be written to, so what it holds goes to others.
        () = is_cut(&mut writer) => None,
    };
    if let Some(last) = last {
        out.say(last);
    }
    drop(out);
    // Its queue ends with the client.
    host.with(|server, _| server.leave(id));
    drop(visit);
    let wrote =
        writer.is_finished() || tokio::time::timeout(LAST_WITHIN, &mut writer).await.is_ok();
    if !wrote {
        tracing::debug!(client = id, "a client left before it had read everything");
        return writer.abort();
    }
    linger(&mut reader).await;
}

/// The end of a connection, in words.
fn over(reason: Option<DetachReason>, message: &str) -> BytesMut {
    let mut last = BytesMut::new();
    let over = Detached {
        reason: reason.map(|reason| reason as u8),
        message: Some(message.to_owned()),
    };
    drop(over.encode(&mut last));
    last
}

/// Write the last that a connection hears, which may be nothing.
pub(super) async fn say_last<R: FrameReader, W: FrameWriter>(
    mut to: W,
    reader: &mut R,
    last: BytesMut,
) {
    let say = async {
        if !last.is_empty() {
            to.write_frame(&last).await?;
            to.flush().await?;
        }
        to.close().await
    };
    if matches!(tokio::time::timeout(LAST_WITHIN, say).await, Ok(Ok(()))) {
        linger(reader).await;
    }
}

/// Wait for the other side to hang up. A network connection that ends before
/// takes with it what was written last.
async fn linger<R: FrameReader>(reader: &mut R) {
    drop(tokio::time::timeout(LAST_WITHIN, reader.drain()).await);
}

/// What a connection may begin with.
enum First {
    Hello(Hello),
    /// It is for a computer that is linked.
    To(To),
}

/// The first message. `Err` has what to say before the connection ends.
async fn greet<R: FrameReader>(reader: &mut R) -> Result<Option<First>, BytesMut> {
    let none = |_| BytesMut::new();
    let first = reader.read_frame_capped(MAX_PRE_HELLO_FRAME_LEN).await;
    let Some(frame) = first.map_err(none)? else {
        return Ok(None);
    };
    let frame = frame.freeze();
    if let Ok(wire::ToServer::Client(FromClient::To(ask))) = wire::ToServer::decode(&frame) {
        return Ok(Some(First::To(ask)));
    }
    let offered = wire::offered_version(&frame).map_err(|_| BytesMut::new())?;
    // Whoever says something else first speaks another protocol.
    let offered = offered.ok_or_else(BytesMut::new)?;
    if offered.major != wire::VERSION.major {
        let mut last = BytesMut::new();
        drop(wire::refuse_version(offered, &mut last));
        return Err(last);
    }
    match wire::ToServer::decode(&frame) {
        Ok(wire::ToServer::Client(FromClient::Hello(hello))) => Ok(Some(First::Hello(hello))),
        _ => Err(BytesMut::new()),
    }
}

/// Hear a client until it is done. What to say to it last, if anything.
async fn listen<R: FrameReader>(
    host: &Host,
    id: u32,
    reader: &mut R,
    out: &Out,
) -> Option<Detached> {
    let bye = |message: Option<String>| Detached {
        reason: None,
        message,
    };
    let mut closed = false;
    loop {
        let next = tokio::select! {
            biased;
            () = out.is_closed(), if !closed => {
                reader.close();
                closed = true;
                continue;
            }
            next = reader.read_frame_capped(MAX_FRAME_LEN) => next,
        };
        let frame = match next {
            Ok(Some(frame)) => frame.freeze(),
            Ok(None) => return None,
            Err(error) => return Some(bye(Some(error.to_string()))),
        };
        match wire::ToServer::decode(&frame) {
            Ok(wire::ToServer::Client(FromClient::Hello(_) | FromClient::To(_))) => {
                return Some(bye(Some("you said hello before".to_owned())));
            }
            Ok(wire::ToServer::Client(message)) => {
                if !host.with(|server, now| server.hear(id, message, now)) {
                    return Some(bye(None));
                }
            }
            Ok(wire::ToServer::Creator(_)) => {
                let why = "a creator speaks JSON lines, not binary client frames";
                return Some(bye(Some(why.to_owned())));
            }
            Err(why) if why.ends_connection() => return Some(bye(Some(why.to_string()))),
            Err(why) => {
                if let Some(answer) = why.answer() {
                    out.say(answer);
                }
            }
        }
        // Many small messages come in one read, and others wait too.
        tokio::task::yield_now().await;
    }
}

/// Until nothing more can be written, unless that is because everything is.
async fn is_cut(writer: &mut JoinHandle<bool>) {
    if matches!(writer.await, Ok(true)) {
        std::future::pending::<()>().await;
    }
}

/// `true` once all that is said to the client is written.
async fn write<W: FrameWriter>(host: Host, id: u32, mut to: W, mut from: Written) -> bool {
    let mut batch = BytesMut::new();
    while from.fill(&mut batch).await {
        let bytes = batch.len();
        let written = to.write_frames(&mut batch, from.ends()).await;
        if written.is_err() || to.flush().await.is_err() {
            return false;
        }
        if from.wrote(bytes) {
            host.with(|server, _| server.caught_up(id));
        }
        batch.clear();
    }
    to.close().await.is_ok()
}

/// What a client says of itself, as others may see it.
fn plain(said: &str) -> String {
    let chars = said.chars().filter(|c| !c.is_control());
    chars.take(NAME_CHARS).collect()
}

impl super::host::Server {
    /// Someone who may come in said hello.
    pub(super) fn join(&mut self, hello: &Hello, who: Who, out: Out) -> u32 {
        let Who {
            grant,
            bearer,
            caller,
            has_left,
            actor,
            link,
            is_own,
        } = who;
        self.last_client += 1;
        let id = self.last_client;
        let chunk = hello.max_chunk_bytes.unwrap_or(CHUNK_BYTES);
        let chunk = chunk.clamp(LEAST_CHUNK, CHUNK_BYTES);
        let you = same::attribution(&caller).map(Box::new);
        let rights = Rights::new(&grant, hello.only_looks == Some(true), &self.known);
        let (rights, caller, kind) = match &hello.within {
            Some(words) => (rights.within(words), within::caller(), within::KIND),
            None => (rights, caller, grant.kind()),
        };
        let told = rights.somewhere(&self.known);
        out.say(HelloOk {
            major: wire::VERSION.major,
            minor: wire::VERSION.minor,
            patch: wire::VERSION.patch,
            server: wire::InstanceId::from_bytes(*self.id.as_bytes()),
            max_chunk_bytes: chunk,
            compression: None,
            typed_stream: None,
            typed_resumed: None,
            host: wire::HostKey::from_bytes(*self.known.host().as_bytes()),
            client: id,
            you,
            features: Some(
                [wire::FOR_READER, wire::FOR_RUN, wire::OPEN_LINK]
                    .map(str::to_owned)
                    .into(),
            ),
            program: format!("phux {}", phux_config::build_name::label()),
            within: hello.within.clone(),
            may: Some(told.may),
            held: Some(told.held),
        });
        let named = hello.features.iter().flatten();
        let features = named.filter(|word| *word == wire::OPEN_LINK);
        let mut client = Client {
            id,
            name: plain(&hello.client_name),
            platform: hello.platform.as_deref().map(plain),
            features: features.take(1).cloned().collect(),
            caller,
            has_left,
            actor,
            rights,
            calls: 0,
            listens: 0,
            kind,
            proof: (!grant.is_owner() || bearer.is_some())
                .then_some(WatchedConnection { grant, bearer }),
            link,
            is_own,
            chunk: usize::try_from(chunk).unwrap_or(usize::MAX),
            wants: wire::Subscription::default(),
            shown: Drawn::default(),
            streams: 0,
            out,
            gone: CancellationToken::new(),
        };
        // Who can't say yes to a link does not count as someone to ask.
        if !is_the_owner(&client) || !client.rights.on(On::Host).has(Verb::Input) {
            client.features.clear();
        }
        let line = wire::ClientLine {
            client: client.reference().into(),
            platform: client.platform.clone(),
            session: None,
            tab: None,
            block: None,
            zoomed: None,
            features: client.features.clone(),
        };
        if client.proof.is_some() {
            self.comes.notify_one();
        }
        record_connection(&client, true);
        self.clients.insert(id, client);
        self.count_clients();
        let news = self.live.client(line);
        self.announce(&news);
        id
    }

    fn count_clients(&self) {
        let others = self.clients.values().filter(|one| !one.is_own);
        self.count.send_replace(others.count());
    }

    /// A client is gone, and so is all it had open.
    pub(super) fn leave(&mut self, id: u32) {
        self.withdraw_clipboard(id);
        self.withdraw_approvals_of(id);
        self.shows_no_more(id);
        self.forward_no_more(id);
        let Some(one) = self.clients.remove(&id) else {
            // It was made to leave.
            return;
        };
        record_connection(&one, false);
        one.gone.cancel();
        self.end_leases_of(id);
        self.keys.withdraw(id);
        self.count_clients();
        for view in self.views.of_client(id) {
            self.end_view(view, wire::EndWhy::Asked, None);
        }
        let news = self.live.client_gone(id);
        self.announce(&news);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn another_user_is_nobody_here() -> io::Result<()> {
        let (here, _there) = UnixStream::pair()?;
        let own = own_peer(&here).ok_or(io::ErrorKind::NotFound)?;
        assert_eq!(own.peer.pid, Some(std::process::id()));
        assert!(!is_of(&own.peer, own.peer.uid + 1));
        Ok(())
    }

    /// What `phux server --ensure` and other probes do. It was logged as
    /// another user who tried to connect.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_probe_that_hung_up_is_not_another_user() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("s");
        let listener = UnixListener::bind(&path)?;
        drop(UnixStream::connect(&path).await?);
        let (here, _) = listener.accept().await?;
        let left = peer_identity_from_uds(&here).err();
        assert!(left.as_ref().is_some_and(has_left), "{left:?}");
        assert!(own_peer(&here).is_none());
        Ok(())
    }
}

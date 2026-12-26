//! Connections: bytes in, bytes out, and nothing of what they mean.

use std::io;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use phux_core::block::Caller;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{FromClient, Hello};
use phux_protocol::v2::server::{Detached, HelloOk};
use phux_protocol::wire::frame::{MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN};
use phux_protocol::wire::framing::split_frame_bounded;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio_util::sync::CancellationToken;

use super::client::{Client, Out, Written};
use super::host::Host;
use super::rights::Rights;
use super::same;
use crate::policy::ConnectionGrant;

/// Most bytes of a picture in one message.
const CHUNK_BYTES: u32 = 256 * 1024;

/// Fewest a client may ask for: less is a mistake, and makes a picture
/// thousands of messages.
const LEAST_CHUNK: u32 = 1024;

/// How long a new connection may take to say hello.
const HELLO_WITHIN: Duration = Duration::from_secs(10);

/// How long a client gets to read the last that is said to it.
const LAST_WITHIN: Duration = Duration::from_secs(2);

/// Take connections until the task is stopped.
pub(super) async fn accept(host: Host, listener: UnixListener) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) if is_mine(&stream) => {
                tokio::task::spawn_local(serve(host.clone(), stream));
            }
            Ok(_) => tracing::warn!("someone else tried to connect"),
            Err(error) => {
                // Out of descriptors, most likely. It passes.
                tracing::warn!(%error, "a connection was not taken");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

fn is_mine(stream: &UnixStream) -> bool {
    let me = nix::unistd::geteuid().as_raw();
    stream.peer_cred().is_ok_and(|peer| peer.uid() == me)
}

/// Reads whole messages off a connection.
struct Reader {
    from: OwnedReadHalf,
    bytes: BytesMut,
    /// Most bytes in one: few until it is known who is there.
    most: u32,
}

impl Reader {
    /// The next one, or `None` at the end. Nothing is lost when this is
    /// dropped.
    async fn next(&mut self) -> io::Result<Option<Bytes>> {
        loop {
            if let Some(frame) =
                split_frame_bounded(&mut self.bytes, self.most).map_err(io::Error::other)?
            {
                return Ok(Some(frame.freeze()));
            }
            if self.from.read_buf(&mut self.bytes).await? == 0 {
                return Ok(None);
            }
        }
    }
}

async fn serve(host: Host, stream: UnixStream) {
    let pid = stream.peer_cred().ok().and_then(|peer| peer.pid());
    let (from, to) = stream.into_split();
    let mut reader = Reader {
        from,
        bytes: BytesMut::new(),
        most: MAX_PRE_HELLO_FRAME_LEN,
    };
    let (out, written) = Out::new();
    let hello = tokio::time::timeout(HELLO_WITHIN, greet(&mut reader)).await;
    let Ok(Ok(Some(hello))) = hello else {
        if let Ok(Err(last)) = hello {
            drop(tokio::time::timeout(LAST_WITHIN, write_last(to, last)).await);
        }
        return;
    };
    reader.most = MAX_FRAME_LEN;
    let id = host.with(|server, _| {
        let caller = server.caller(pid);
        server.join(&hello, &ConnectionGrant::owner(), caller, out.clone())
    });
    let mut writer = tokio::task::spawn_local(write(host.clone(), id, to, written));
    let last = tokio::select! {
        last = listen(&host, id, &mut reader, &out) => last,
        () = out.is_over() => None,
        // It can't be written to, so what it holds goes to others.
        _ = &mut writer => None,
    };
    if let Some(last) = last {
        out.say(last);
    }
    drop(out);
    // Its queue ends with the client.
    host.with(|server, _| server.leave(id));
    if !writer.is_finished()
        && tokio::time::timeout(LAST_WITHIN, &mut writer)
            .await
            .is_err()
    {
        tracing::debug!(client = id, "a client left before it had read everything");
    }
}

/// The first message. `Err` has what to say before the connection ends.
async fn greet(reader: &mut Reader) -> Result<Option<Hello>, BytesMut> {
    let none = |_| BytesMut::new();
    let Some(frame) = reader.next().await.map_err(none)? else {
        return Ok(None);
    };
    let offered = wire::offered_version(&frame).map_err(|_| BytesMut::new())?;
    // Whoever says something else first speaks another protocol.
    let offered = offered.ok_or_else(BytesMut::new)?;
    if offered.major != wire::VERSION.major {
        let mut last = BytesMut::new();
        drop(wire::refuse_version(offered, &mut last));
        return Err(last);
    }
    match wire::ToServer::decode(&frame) {
        Ok(wire::ToServer::Client(FromClient::Hello(hello))) => Ok(Some(hello)),
        _ => Err(BytesMut::new()),
    }
}

/// Hear a client until it is done. What to say to it last, if anything.
async fn listen(host: &Host, id: u32, reader: &mut Reader, out: &Out) -> Option<Detached> {
    let bye = |message: Option<String>| Detached {
        reason: None,
        message,
    };
    loop {
        let frame = match reader.next().await {
            Ok(Some(frame)) => frame,
            Ok(None) => return None,
            Err(error) => return Some(bye(Some(error.to_string()))),
        };
        match wire::ToServer::decode(&frame) {
            Ok(wire::ToServer::Client(FromClient::Hello(_))) => {
                return Some(bye(Some("you said hello before".to_owned())));
            }
            Ok(wire::ToServer::Client(message)) => {
                if !host.with(|server, now| server.hear(id, message, now)) {
                    return Some(bye(None));
                }
            }
            Ok(wire::ToServer::Creator(_)) => {
                let why = "no creator connects to this server yet";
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

async fn write_last(mut to: OwnedWriteHalf, last: BytesMut) -> io::Result<()> {
    to.write_all(&last).await?;
    to.shutdown().await
}

async fn write(host: Host, id: u32, mut to: OwnedWriteHalf, mut from: Written) {
    let mut batch = BytesMut::new();
    while from.fill(&mut batch).await {
        if to.write_all(&batch).await.is_err() {
            return;
        }
        if from.wrote(batch.len()) {
            host.with(|server, _| server.caught_up(id));
        }
        batch.clear();
    }
    drop(to.shutdown().await);
}

impl super::host::Server {
    /// A client said hello. `grant` is what it may do, and `caller` who it is.
    pub(super) fn join(
        &mut self,
        hello: &Hello,
        grant: &ConnectionGrant,
        caller: Caller,
        out: Out,
    ) -> u32 {
        self.last_client += 1;
        let id = self.last_client;
        let chunk = hello.max_chunk_bytes.unwrap_or(CHUNK_BYTES);
        let chunk = chunk.clamp(LEAST_CHUNK, CHUNK_BYTES);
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
            you: same::attribution(&caller).map(Box::new),
            features: None,
            program: concat!("phux2-server ", env!("CARGO_PKG_VERSION")).to_owned(),
        });
        let client = Client {
            id,
            name: hello.client_name.clone(),
            platform: hello.platform.clone(),
            caller,
            rights: Rights::new(grant, hello.only_looks == Some(true), &self.known),
            calls: 0,
            kind: grant.kind(),
            chunk: usize::try_from(chunk).unwrap_or(usize::MAX),
            wants: wire::Subscription::default(),
            streams: 0,
            out,
            gone: CancellationToken::new(),
        };
        let line = wire::ClientLine {
            client: client.reference().into(),
            platform: client.platform.clone(),
            session: None,
            tab: None,
            block: None,
            zoomed: None,
        };
        self.clients.insert(id, client);
        let news = self.live.client(line);
        self.announce(&news);
        id
    }

    /// A client is gone, and so is all it had open.
    pub(super) fn leave(&mut self, id: u32) {
        self.end_leases_of(id);
        self.withdraw_approvals_of(id);
        if let Some(one) = self.clients.remove(&id) {
            one.gone.cancel();
        }
        for view in self.views.of_client(id) {
            self.end_view(view, wire::EndWhy::Asked, None);
        }
        let news = self.live.client_gone(id);
        self.announce(&news);
    }
}

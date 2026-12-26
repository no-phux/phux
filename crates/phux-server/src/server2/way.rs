//! A client's way to a computer that this server has linked.
//!
//! The connection becomes one to that computer. Its server hears the client
//! and answers it, and nothing here knows what is said. So any
//! kind of block crosses, one from a later version too.
//!
//! What is read here is the first message alone, which has to be `HELLO`: what
//! only a server may write there is taken off, and for a paired device it says
//! what that may do there at most ([`super::within`]). Nothing can be said before it or
//! instead of it, and a 2.0 server ends a connection on which a second one
//! comes. So a client that only looks does so there as well. Of what comes
//! back the first message is looked at too: it says which host that is, and that
//! the device is held to that. Nothing more is passed on before it.
//!
//! One frame is held for each direction. Who does not read slows only what
//! comes to it, and neither other clients nor what it says itself.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::rc::Rc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use phux_protocol::ids::SatelliteHost;
use phux_protocol::v2::client::To;
use phux_protocol::v2::server::{Done, Failed};
use phux_protocol::v2::{FromClient, FromServer, ToClient, ToServer};
use phux_protocol::wire::frame::{ErrorCode, MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN, TYPE_HELLO};
use phux_protocol::wire::framing::LENGTH_PREFIX_LEN;
use phux_protocol::wire::ssh_origin::restamp_hello;
use tokio::sync::oneshot;

use super::host::Host;
use super::listeners::{Visit, Who, pid_of, refused};
use super::rights::Rights;
use super::socket::{HELLO_WITHIN, LAST_WITHIN, say_last};
use super::watch::Passing;
use super::within;
use crate::auth::ConnectionIdentity;
use crate::hub::adopt::SatelliteAdopter;
use crate::hub::link::{NetLinkTransport, RawReader, RawWriter, dial_raw};
use crate::hub::{HubTable, SatelliteSource, SatelliteTarget};
use crate::policy::{Revocation, WatchedConnection};
use crate::state::ClientId;
use crate::transport::{FrameReader, FrameWriter};

/// How long a computer may take to be reached: less than a client waits, so
/// that it hears why.
pub(super) const DIAL_WITHIN: Duration = Duration::from_secs(12);

/// Most ways that are open at once: of one program, and of all.
const MOST_OF_ONE: usize = 32;
const MOST: usize = 128;

/// What the ways need, and how many are open for each process.
#[derive(Debug)]
pub(super) struct Ways {
    linked: SatelliteSource,
    transport: NetLinkTransport,
    /// Those who connect to this server by themselves.
    inbound: SatelliteAdopter,
    open: RefCell<BTreeMap<Option<i32>, usize>>,
}

/// One of them, until it is dropped.
struct Counted {
    ways: Rc<Ways>,
    pid: Option<i32>,
}

impl Drop for Counted {
    fn drop(&mut self) {
        let mut open = self.ways.open.borrow_mut();
        if let Some(count) = open.get_mut(&self.pid) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.pid);
            }
        }
    }
}

impl Ways {
    pub(super) fn new(linked: SatelliteSource, ssh: OsString) -> Rc<Self> {
        let inbound = SatelliteAdopter::default();
        Rc::new(Self {
            linked,
            transport: NetLinkTransport::new(ssh, inbound.clone()),
            inbound,
            open: RefCell::default(),
        })
    }

    /// Where the computers that connect by themselves are taken in.
    pub(super) fn inbound(&self) -> SatelliteAdopter {
        self.inbound.clone()
    }

    pub(super) fn linked(&self) -> Result<HubTable, String> {
        HubTable::from_registry(&self.linked.read()?).map_err(|why| why.to_string())
    }

    /// Take in those that the config names now, and nobody else.
    pub(super) fn follow(&self) -> Result<(), String> {
        let linked = self.linked()?;
        let inbound = linked.iter();
        let inbound = inbound.filter(|(_, one)| matches!(one.target, SatelliteTarget::Inbound));
        let hosts: Vec<_> = inbound.map(|(host, _)| host.clone()).collect();
        self.inbound.accept_only(&hosts);
        Ok(())
    }

    fn count(self: &Rc<Self>, pid: Option<i32>) -> Result<Counted, String> {
        let mut open = self.open.borrow_mut();
        let mine = open.get(&pid).copied().unwrap_or_default();
        // A device has no process here, and only so many connections at all.
        let is_full = pid.is_some() && mine >= MOST_OF_ONE;
        if is_full || open.values().sum::<usize>() >= MOST {
            return Err("too many connections to linked computers are open".to_owned());
        }
        open.insert(pid, mine + 1);
        Ok(Counted {
            ways: self.clone(),
            pid,
        })
    }

    /// Reach the computer of that name. The registry is read each time, so one
    /// that was linked a moment ago is found.
    pub(super) async fn dial(&self, computer: &str) -> Result<(RawReader, RawWriter), String> {
        let linked = self.linked()?;
        let host = SatelliteHost::new(computer);
        let entry = linked.get(&host).ok_or_else(|| not_linked(computer))?;
        tokio::time::timeout(DIAL_WITHIN, dial_raw(&self.transport, &host, entry))
            .await
            .map_err(|_| format!("'{computer}' did not answer"))?
            .map_err(|why| format!("'{computer}' is not reached: {why}"))
    }
}

/// What the computer there is told of who comes, which hears anybody on this
/// way as the owner's own program.
enum Pass {
    /// It is the owner.
    Whole,
    /// What a paired device may do there. It says that it holds it to that, or
    /// the way ends: a server that knows nothing of this would not.
    Within(Vec<String>),
}

impl Pass {
    fn of(host: &Host, who: &Who, computer: &str) -> Result<Self, String> {
        let is_owners =
            host.with(|server, _| Rights::new(&who.grant, false, &server.known).is_owners());
        if is_owners {
            return Ok(Self::Whole);
        }
        within::words(&who.grant, computer)
            .map(Self::Within)
            .ok_or_else(|| not_linked(computer))
    }

    /// The first message as the computer there is to hear it.
    fn stamp(&self, hello: BytesMut) -> Result<BytesMut, String> {
        let Self::Within(words) = self else {
            let stamped = restamp_hello(&hello, None);
            return Ok(stamped.map_or(hello, |stamped| BytesMut::from(&*stamped)));
        };
        let Ok(ToServer::Client(FromClient::Hello(mut hello))) = ToServer::decode(&hello.freeze())
        else {
            return Err("this HELLO is not one of phux 2.0".to_owned());
        };
        hello.ssh_origin = None;
        hello.within = Some(words.clone());
        let mut stamped = BytesMut::new();
        FromClient::from(hello)
            .encode(&mut stamped)
            .map_err(|why| why.to_string())?;
        Ok(stamped)
    }

    /// What the first answer from there means.
    fn judge(&self, answer: Option<&FromServer>) -> Answered {
        let Self::Within(words) = self else {
            return Answered::Kept;
        };
        match answer {
            Some(FromServer::Client(ToClient::HelloOk(hello)))
                if hello.within.as_ref() == Some(words) =>
            {
                Answered::Kept
            }
            Some(FromServer::Client(ToClient::Failed(_) | ToClient::Detached(_))) => {
                Answered::Refused
            }
            _ => Answered::Unheeded,
        }
    }
}

enum Answered {
    /// The client may go on.
    Kept,
    /// It isn't let in there, and hears why.
    Refused,
    /// The server there doesn't say that it holds the client to anything.
    Unheeded,
}

fn not_linked(computer: &str) -> String {
    format!("no computer called '{computer}' is linked here")
}

/// The way of a paired device, which ends with its record.
struct Watched<'a> {
    host: &'a Host,
    client: u32,
    ends: oneshot::Receiver<Revocation>,
    _visit: Option<Visit>,
}

impl Drop for Watched<'_> {
    fn drop(&mut self) {
        self.host
            .with(|server, _| server.passing.remove(&self.client));
    }
}

impl<'a> Watched<'a> {
    /// `None` for the owner's own program.
    fn new(host: &'a Host, who: Who, identity: &ConnectionIdentity) -> Option<Self> {
        let Who { grant, bearer, .. } = who;
        if grant.is_owner() && bearer.is_none() {
            return None;
        }
        let (cut, ends) = oneshot::channel();
        let client = host.with(|server, _| {
            server.last_client += 1;
            let client = server.last_client;
            let proof = WatchedConnection {
                client: ClientId(client.into()),
                grant,
                bearer,
            };
            server.passing.insert(client, Passing { proof, ends: cut });
            server.comes.notify_one();
            client
        });
        Some(Self {
            host,
            client,
            ends,
            _visit: Visit::begins(client, identity),
        })
    }

    async fn ended(watched: Option<&mut Self>) -> Revocation {
        match watched {
            Some(watched) => match (&mut watched.ends).await {
                Ok(why) => why,
                Err(_) => std::future::pending().await,
            },
            None => std::future::pending().await,
        }
    }
}

/// Give the client its way, and carry it until either end goes.
pub(super) async fn carry<R: FrameReader, W: FrameWriter>(
    host: &Host,
    ways: Rc<Ways>,
    identity: &ConnectionIdentity,
    who: Who,
    ask: To,
    mut reader: R,
    to: W,
) {
    let opened = async {
        let pass = Pass::of(host, &who, &ask.computer)?;
        let counted = ways.count(pid_of(identity))?;
        Ok::<_, String>((pass, counted, ways.dial(&ask.computer).await?))
    };
    let (pass, _counted, there) = match opened.await {
        Ok(opened) => opened,
        Err(why) => {
            refused(identity, "computer");
            return say_last(to, &mut reader, failed(Some(ask.request_id), why)).await;
        }
    };
    let mut watched = Watched::new(host, who, identity);
    tokio::select! {
        () = pass_on(host, &pass, &ask, (reader, to), there) => {}
        why = Watched::ended(watched.as_mut()) => {
            tracing::info!(?why, "a way ended with the record of its device");
        }
    }
}

async fn pass_on<R: FrameReader, W: FrameWriter>(
    host: &Host,
    pass: &Pass,
    ask: &To,
    (mut reader, mut to): (R, W),
    (mut from_there, mut to_there): (RawReader, RawWriter),
) {
    let done = Done {
        request_id: ask.request_id,
        operation: None,
    };
    if !write(&mut to, &framed(done)).await {
        return;
    }
    let hello = tokio::time::timeout(
        HELLO_WITHIN,
        reader.read_frame_capped(MAX_PRE_HELLO_FRAME_LEN),
    )
    .await;
    let Ok(Ok(Some(hello))) = hello else {
        return;
    };
    if hello.get(LENGTH_PREFIX_LEN) != Some(&TYPE_HELLO) {
        return say_last(
            to,
            &mut reader,
            failed(None, "HELLO comes first".to_owned()),
        )
        .await;
    }
    let greeted = async {
        let sent = to_there.send(&pass.stamp(hello)?).await;
        // ssh may still be signing in. Where it has ended, this has the reason,
        // and the write failed only for that.
        let first = tokio::time::timeout(DIAL_WITHIN, from_there.next()).await;
        match (first, sent) {
            (Err(_) | Ok(Ok(None)), Err(why)) => Err(why),
            (Err(_), Ok(())) => Err(format!("'{}' did not answer", ask.computer)),
            (Ok(first), _) => first,
        }
    };
    let first = match greeted.await {
        Ok(Some(first)) => first,
        Ok(None) => return,
        Err(why) => return say_last(to, &mut reader, failed(None, why)).await,
    };
    let answer = FromServer::decode(&Bytes::copy_from_slice(&first)).ok();
    if let Some(FromServer::Client(ToClient::HelloOk(hello))) = &answer {
        host.with(|server, _| server.reached(&ask.computer, hello.host));
    }
    match pass.judge(answer.as_ref()) {
        Answered::Kept => {}
        Answered::Refused => return say_last(to, &mut reader, BytesMut::from(&*first)).await,
        Answered::Unheeded => {
            let why = format!(
                "phux on '{}' has to be updated before a paired device reaches it",
                ask.computer
            );
            return say_last(to, &mut reader, failed(None, why)).await;
        }
    }
    if !write(&mut to, &first).await {
        return;
    }
    let mut back = std::pin::pin!(back(from_there, to));
    let said = tokio::select! {
        said = there(reader, to_there) => said,
        () = &mut back => return,
    };
    if let Err(why) = said {
        tracing::info!(%why, "a way to a linked computer ended");
    }
    // What the client said last may have an answer.
    drop(tokio::time::timeout(LAST_WITHIN, back).await);
}

/// Pass on what the client says. The way there closes behind the last of it.
async fn there<R: FrameReader>(mut reader: R, mut to_there: RawWriter) -> Result<(), String> {
    loop {
        let frame = tokio::select! {
            frame = reader.read_frame_capped(MAX_FRAME_LEN) => frame,
            () = to_there.due() => {
                to_there.keep_alive().await?;
                continue;
            }
        };
        match frame {
            Ok(Some(frame)) => to_there.send(&frame).await?,
            Ok(None) => return Ok(()),
            Err(why) => return Err(why.to_string()),
        }
    }
}

/// Pass on what the computer says.
async fn back<W: FrameWriter>(mut from_there: RawReader, mut to: W) {
    loop {
        match from_there.next().await {
            Ok(Some(frame)) => {
                if !write(&mut to, &frame).await {
                    return;
                }
            }
            Ok(None) => return,
            Err(why) => {
                tracing::info!(%why, "a way to a linked computer ended");
                return;
            }
        }
    }
}

fn failed(request_id: Option<u32>, message: String) -> BytesMut {
    framed(Failed {
        request_id,
        code: ErrorCode::SatelliteUnreachable,
        message,
        refusal: None,
        outcome: None,
        operation: None,
    })
}

/// Whether the client is still there to read it.
async fn write<W: FrameWriter>(to: &mut W, frame: &[u8]) -> bool {
    to.write_frame(frame).await.is_ok() && to.flush().await.is_ok()
}

/// A message as it is sent. One that can't be written is empty.
fn framed(message: impl Into<ToClient>) -> BytesMut {
    let mut frame = BytesMut::new();
    drop(message.into().encode(&mut frame));
    frame
}

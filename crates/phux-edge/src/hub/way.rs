//! A client's way to a computer that this server has linked.
//!
//! The connection becomes one to that computer. Its server hears the client
//! and answers it, and nothing here knows what is said. So any
//! kind of block crosses, one from a later version too.
//!
//! What is read here is the first message alone, which has to be `HELLO`: what
//! only a server may write there is taken off, and for a paired device it says
//! what that may do there at most ([`Pass::Within`]). Nothing can be said before
//! it or instead of it, and the server ends a connection on which a second one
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
use phux_dial::hub::or_beside;
use phux_protocol::ids::SatelliteHost;
use phux_protocol::v2::client::To;
use phux_protocol::v2::server::{Done, Failed};
use phux_protocol::v2::{FromClient, FromServer, HostKey, ToClient, ToServer};
use phux_protocol::wire::frame::{ErrorCode, MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN, TYPE_HELLO};
use phux_protocol::wire::framing::LENGTH_PREFIX_LEN;
use phux_protocol::wire::ssh_origin::restamp_hello;

use super::adopt::SatelliteAdopter;
use super::link::{NetLinkTransport, RawReader, RawWriter, dial_raw};
use super::{HubTable, SatelliteSource, SatelliteTarget};
use crate::transport::last::{LAST_WITHIN, say_last};
use crate::transport::{FrameReader, FrameWriter, HELLO_WITHIN};

/// How long a computer may take to be reached: less than a client waits, so
/// that it hears why.
const DIAL_WITHIN: Duration = Duration::from_secs(12);

/// How long the server beside a 1.x one may take: it is on a computer that has
/// just answered.
const BESIDE_WITHIN: Duration = Duration::from_secs(3);

/// Hears that the computer of that name is there, and which host it is.
pub type Reached = Rc<dyn Fn(&str, HostKey)>;

/// A way, and the first that came back on it.
pub type Greeted = ((RawReader, RawWriter), Vec<u8>);

/// Most ways that are open at once: of one program, and of all.
const MOST_OF_ONE: usize = 32;
const MOST: usize = 128;

/// What the ways need, and how many are open for each process.
#[derive(Debug)]
pub struct Ways {
    linked: SatelliteSource,
    transport: NetLinkTransport,
    /// Those who connect to this server by themselves.
    inbound: SatelliteAdopter,
    open: RefCell<BTreeMap<Option<i32>, usize>>,
}

/// One of them, until it is dropped.
#[derive(Debug)]
pub struct Counted {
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
    /// Those to the computers that `linked` names, over the program `ssh` where
    /// it has to be. `work_store` is for what computers that joined keep here.
    #[must_use]
    pub fn new(
        linked: SatelliteSource,
        ssh: OsString,
        work_store: Option<phux_work::Client>,
    ) -> Rc<Self> {
        let inbound = SatelliteAdopter::new(work_store);
        Rc::new(Self {
            linked,
            transport: NetLinkTransport::new(ssh, inbound.clone()),
            inbound,
            open: RefCell::default(),
        })
    }

    /// Where the computers that connect by themselves are taken in.
    #[must_use]
    pub fn inbound(&self) -> SatelliteAdopter {
        self.inbound.clone()
    }

    /// What the config links now.
    ///
    /// # Errors
    ///
    /// It can't be read.
    pub fn linked(&self) -> Result<HubTable, String> {
        HubTable::from_registry(&self.linked.read()?).map_err(|why| why.to_string())
    }

    /// Take in those that the config names now, and nobody else.
    ///
    /// # Errors
    ///
    /// The config can't be read.
    pub fn follow(&self) -> Result<(), String> {
        let linked = self.linked()?;
        let inbound = linked.iter();
        let inbound = inbound.filter(|(_, one)| matches!(one.target, SatelliteTarget::Inbound));
        let hosts: Vec<_> = inbound.map(|(host, _)| host.clone()).collect();
        self.inbound.accept_only(&hosts);
        Ok(())
    }

    /// One more that is open, of the program with that number if it has one here.
    ///
    /// # Errors
    ///
    /// There are too many already.
    pub fn count(self: &Rc<Self>, pid: Option<i32>) -> Result<Counted, String> {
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

    /// Reach the computer of that name, also where its 2.0 server is from when the
    /// 1.x one ended until it has the port itself. The registry is read each time, so one
    /// that was linked a moment ago is found.
    ///
    /// # Errors
    ///
    /// Why it is not reached, for a person.
    pub async fn dial(&self, computer: &str) -> Result<(RawReader, RawWriter), String> {
        let linked = self.linked()?;
        let host = SatelliteHost::new(computer);
        let entry = linked.get(&host).ok_or_else(|| not_linked(computer))?;
        let beside = entry.beside_old();
        let beside = beside.as_ref().map(|beside| async {
            let made = dial_raw(&self.transport, &host, beside);
            tokio::time::timeout(BESIDE_WITHIN, made).await.ok()?.ok()
        });
        let first = dial_raw(&self.transport, &host, entry);
        // Boxed: two dials are long.
        let made = Box::pin(or_beside(first, beside, |why| why.is_unanswered));
        tokio::time::timeout(DIAL_WITHIN, made)
            .await
            .map_err(|_| format!("'{computer}' did not answer"))?
            .map_err(|why| format!("'{computer}' is not reached: {why}"))
    }

    /// Say `hello` on `way`, and beside it if a 1.x server has the port. Gives
    /// the way on which a server answered, and what it said first.
    ///
    /// # Errors
    ///
    /// Why none did, for a person.
    pub async fn greet(
        &self,
        mut way: (RawReader, RawWriter),
        hello: &[u8],
        computer: &str,
    ) -> Result<Option<Greeted>, String> {
        let first = match greet(&mut way, hello, computer).await? {
            Ok(Some(first)) if !is_old(&first) => return Ok(Some((way, first))),
            first => first,
        };
        if let Some(why) = way.0.refusal() {
            return Err(format!("'{computer}' is not reached: {why}"));
        }
        // Over QUIC a 1.x server hangs up before its refusal is out. Nothing
        // but HELLO was said, so it can be said again.
        if let Some(beside) = self.beside(computer, hello).await {
            return Ok(Some(beside));
        }
        Ok(first?.map(|first| (way, first)))
    }

    /// Say `hello` to the server beside the one that has the port. `None`
    /// if none answers there.
    async fn beside(&self, computer: &str, hello: &[u8]) -> Option<Greeted> {
        let host = SatelliteHost::new(computer);
        let entry = self.linked().ok()?.get(&host)?.beside_old()?;
        let greeted = async {
            let mut there = dial_raw(&self.transport, &host, &entry).await.ok()?;
            let first = greet(&mut there, hello, computer).await.ok()?.ok()??;
            (!is_old(&first)).then_some((there, first))
        };
        tokio::time::timeout(BESIDE_WITHIN, greeted).await.ok()?
    }
}

/// What the computer there is told of who comes, which hears anybody on this
/// way as the owner's own program.
#[derive(Debug)]
pub enum Pass {
    /// It is the owner.
    Whole,
    /// What a paired device may do there. It says that it holds it to that, or
    /// the way ends: a server that knows nothing of this would not.
    Within(Vec<String>),
}

impl Pass {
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

/// What somebody hears who asks for a computer that is not for them.
#[must_use]
pub fn not_linked(computer: &str) -> String {
    format!("no computer called '{computer}' is linked here")
}

/// Say the first message there, and hear what comes back: a frame, its end, or
/// why there is none. Fails when nothing comes in time.
async fn greet(
    (from_there, to_there): &mut (RawReader, RawWriter),
    hello: &[u8],
    computer: &str,
) -> Result<Result<Option<Vec<u8>>, String>, String> {
    let sent = to_there.send(hello).await;
    // ssh may still be signing in. Where it has ended, this has the reason,
    // and the write failed only for that.
    let first = tokio::time::timeout(DIAL_WITHIN, from_there.next()).await;
    match (first, sent) {
        (Err(_), Err(why)) => Err(why),
        (Err(_), Ok(())) => Err(format!("'{computer}' did not answer")),
        (Ok(Ok(None)), Err(why)) => Ok(Err(why)),
        (Ok(first), _) => Ok(first),
    }
}

/// Whether that is what a 1.x server says to a client of 2.0.
fn is_old(first: &[u8]) -> bool {
    let first = FromServer::decode(&Bytes::copy_from_slice(first));
    matches!(first, Ok(FromServer::Client(ToClient::Failed(no))) if no.code == ErrorCode::VersionIncompatible)
}

/// Pass on what both say, from the client's `HELLO` on, until either end goes.
pub async fn pass_on<R: FrameReader, W: FrameWriter>(
    reached: &Reached,
    ways: &Ways,
    pass: &Pass,
    ask: &To,
    (mut reader, mut to): (R, W),
    way: (RawReader, RawWriter),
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
    let hello = match pass.stamp(hello) {
        Ok(hello) => hello,
        Err(why) => return say_last(to, &mut reader, failed(None, why)).await,
    };
    let greeted = ways.greet(way, &hello, &ask.computer).await;
    let (way, first) = match greeted {
        Ok(Some(greeted)) => greeted,
        Ok(None) => return,
        Err(why) => return say_last(to, &mut reader, failed(None, why)).await,
    };
    let (from_there, to_there) = way;
    let answer = FromServer::decode(&Bytes::copy_from_slice(&first)).ok();
    if let Some(FromServer::Client(ToClient::HelloOk(hello))) = &answer {
        reached(&ask.computer, hello.host);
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

/// That it is not reached, as a message.
#[must_use]
pub fn failed(request_id: Option<u32>, message: String) -> BytesMut {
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

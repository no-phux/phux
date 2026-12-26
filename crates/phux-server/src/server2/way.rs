//! A client's way to a computer that this server has linked.
//!
//! The connection becomes one to that computer. Its server hears the client
//! and answers it, and nothing here knows what is said. So any kind of block crosses, one from a later version too.
//!
//! What is read here is the first message alone, which has to be `HELLO`: what
//! only a server may write there is taken off. Nothing can be said before it or
//! instead of it, and a 2.0 server ends a connection on which a second one
//! comes. So a client that only looks does so there as well. Of what comes
//! back the first message is looked at too: it says which host that is.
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
use phux_protocol::v2::server::{Done, Failed, ToClient};
use phux_protocol::v2::{FromServer, HostKey};
use phux_protocol::wire::frame::{ErrorCode, MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN, TYPE_HELLO};
use phux_protocol::wire::framing::LENGTH_PREFIX_LEN;
use phux_protocol::wire::ssh_origin::restamp_hello;

use super::host::Host;
use super::listeners::{Who, pid_of};
use super::socket::{HELLO_WITHIN, LAST_WITHIN, linger};
use crate::auth::ConnectionIdentity;
use crate::hub::adopt::SatelliteAdopter;
use crate::hub::link::{NetLinkTransport, RawReader, RawWriter, dial_raw};
use crate::hub::{HubTable, SatelliteSource, SatelliteTarget};
use crate::transport::{FrameReader, FrameWriter};

/// How long a computer may take to be reached: less than a client waits, so
/// that it hears why.
const DIAL_WITHIN: Duration = Duration::from_secs(12);

/// Most ways that are open at once: of one program, and of all.
const MOST_OF_ONE: usize = 32;
const MOST: usize = 128;

/// What the ways need, and how many are open for each process.
pub(super) struct Ways {
    linked: SatelliteSource,
    transport: NetLinkTransport,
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
        Rc::new(Self {
            linked,
            transport: NetLinkTransport::new(ssh, SatelliteAdopter::default()),
            open: RefCell::default(),
        })
    }

    fn count(self: &Rc<Self>, pid: Option<i32>) -> Result<Counted, String> {
        let mut open = self.open.borrow_mut();
        let mine = open.get(&pid).copied().unwrap_or_default();
        if mine >= MOST_OF_ONE || open.values().sum::<usize>() >= MOST {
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
    async fn dial(&self, computer: &str) -> Result<(RawReader, RawWriter), String> {
        let linked = HubTable::from_registry(&self.linked.read()?);
        let linked = linked.map_err(|why| why.to_string())?;
        let host = SatelliteHost::new(computer);
        let entry = linked
            .get(&host)
            .ok_or_else(|| format!("no computer called '{computer}' is linked here"))?;
        if matches!(entry.target, SatelliteTarget::Inbound) {
            return Err(format!(
                "'{computer}' connects to this computer by itself, and a 2.0 server can't use that yet"
            ));
        }
        tokio::time::timeout(DIAL_WITHIN, dial_raw(&self.transport, &host, entry))
            .await
            .map_err(|_| format!("'{computer}' did not answer"))?
            .map_err(|why| format!("'{computer}' is not reached: {why}"))
    }
}

/// Give the client its way, and carry it until either end goes.
///
/// That is for the owner alone: the computer there would hear anybody as this
/// server's owner.
pub(super) async fn carry<R: FrameReader, W: FrameWriter>(
    host: &Host,
    ways: Rc<Ways>,
    identity: &ConnectionIdentity,
    who: &Who,
    ask: To,
    mut reader: R,
    mut to: W,
) {
    if !who.grant.is_owner() {
        let why = "only the owner at this computer reaches others through it";
        let no = Failed {
            code: ErrorCode::PermissionDenied,
            ..failed(Some(ask.request_id), why.to_owned())
        };
        say(&mut to, no).await;
        drop(to.close().await);
        return linger(&mut reader).await;
    }
    let pid = pid_of(identity);
    let opened = async {
        let counted = ways.count(pid)?;
        Ok::<_, String>((counted, ways.dial(&ask.computer).await?))
    };
    let (_counted, (from_there, mut to_there)) = match opened.await {
        Ok(opened) => opened,
        Err(why) => return say(&mut to, failed(Some(ask.request_id), why)).await,
    };
    let done = Done {
        request_id: ask.request_id,
        operation: None,
    };
    say(&mut to, done).await;
    let hello = tokio::time::timeout(
        HELLO_WITHIN,
        reader.read_frame_capped(MAX_PRE_HELLO_FRAME_LEN),
    )
    .await;
    let Ok(Ok(Some(hello))) = hello else {
        return;
    };
    if hello.get(LENGTH_PREFIX_LEN) != Some(&TYPE_HELLO) {
        return say(&mut to, failed(None, "HELLO comes first".to_owned())).await;
    }
    let stamped = restamp_hello(&hello, None);
    if let Err(why) = to_there.send(stamped.as_deref().unwrap_or(&hello)).await {
        return say(&mut to, failed(None, why)).await;
    }
    let mut back = std::pin::pin!(back(from_there, to, |hello| {
        host.with(|server, _| server.reached(&ask.computer, hello));
    }));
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
async fn back<W: FrameWriter>(mut from_there: RawReader, mut to: W, is_host: impl Fn(HostKey)) {
    let mut has_answered = false;
    loop {
        match from_there.next().await {
            Ok(Some(frame)) => {
                if !has_answered && let Some(host) = host_in(&frame) {
                    is_host(host);
                }
                has_answered = true;
                if to.write_frame(&frame).await.is_err() || to.flush().await.is_err() {
                    return;
                }
            }
            Ok(None) => return,
            Err(why) => {
                tracing::info!(%why, "a way to a linked computer ended");
                // Until the first answer ssh may still have been signing in.
                // A client of either protocol can read this message.
                if !has_answered {
                    say(&mut to, failed(None, why)).await;
                }
                return;
            }
        }
    }
}

/// Which host answers, when it does.
fn host_in(frame: &[u8]) -> Option<HostKey> {
    match FromServer::decode(&Bytes::copy_from_slice(frame)) {
        Ok(FromServer::Client(ToClient::HelloOk(hello))) => Some(hello.host),
        _ => None,
    }
}

const fn failed(request_id: Option<u32>, message: String) -> Failed {
    Failed {
        request_id,
        code: ErrorCode::SatelliteUnreachable,
        message,
        refusal: None,
        outcome: None,
        operation: None,
    }
}

async fn say<W: FrameWriter>(to: &mut W, message: impl Into<ToClient>) {
    let mut frame = BytesMut::new();
    if message.into().encode(&mut frame).is_ok() {
        // A client that is gone hears nothing.
        let written = async {
            to.write_frame(&frame).await?;
            to.flush().await
        };
        drop(tokio::time::timeout(LAST_WITHIN, written).await);
    }
}

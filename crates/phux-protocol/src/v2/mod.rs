//! Protocol 2.0, beside 1.x until it replaces it.
//!
//! Unfinished, and compiled only with the `line2` feature. No 1.x code may
//! look at it, and no released program speaks it.
//!
//! # Reading a connection
//!
//! Framing is [`crate::wire::framing`], as in 1.x. A server takes the first
//! frame to [`offered_version`] before anything else and turns another major
//! version away with [`refuse_version`]. After that it reads each frame with
//! [`ToServer::decode`]; a client uses [`FromServer::decode`]. A message that
//! [`Fault::is_unknown`] is answered `UNSUPPORTED`, and the connection goes
//! on.
//!
//! # How things are written
//!
//! - **Numbers, bytes and names** are numbered binary fields. Everything
//!   sent per key or per chunk is only that, and names its view by stream
//!   number.
//! - **Records and requests about them** ([`Record`]) are JSON in the exact
//!   shape `phux_core::block` stores. That is how an unknown field, choice or
//!   creator can go from one host's store through another's and come out
//!   whole. `phux-wire-fixtures` checks the shapes against each other.
//! - **What a creator owns** ([`Opaque`], [`Data`]) is a field of its own,
//!   never inside a record. Nothing here reads it or prints it.
//!
//! # What becomes of something unknown
//!
//! | Where | Then |
//! | --- | --- |
//! | A message | `UNSUPPORTED`, with its request number |
//! | A field of a message | Skipped; kept when a hub passes the message on ([`relay`]) |
//! | A creator, flavor, format, method, reason or feature name | It is text, so it is ordinary data |
//! | A field or choice in any other record | Kept and written back ([`Extra`], [`Kept`], [`Open`]) |
//! | A field or choice in a request | Refused, because doing half of what was asked is worse. The exception is what goes into a row as it is ([`Split`], [`ActsFor::One`]), which the row then keeps |
//! | A choice the rules depend on, such as [`Home`] or [`RunState`] | Refused, wherever it is |
//!
//! `docs/spec/wire-schema-2.json` lists every message, field and record. It
//! is generated from the declarations here.

mod ask;
pub mod client;
pub mod creator;
mod declaration;
mod event;
mod facts;
mod fault;
mod greeting;
mod json;
mod keys;
mod layout;
mod message;
mod names;
mod open;
mod party;
mod record;
pub mod relay;
mod request;
mod run;
pub mod server;
mod session;
mod status;
mod value;
mod view;

pub use ask::{
    AnswerBy, Ask, AskForm, AskItem, AskOption, Reply, TELL, TOLD, Tell, TellResult, Verdict,
    WhenBusy,
};
pub use client::{Act, FromClient, Hello, Hold, Target};
pub use creator::{FromCreator, ToCreator};
pub use declaration::{
    CONTRACT, ControlClass, Declaration, Delivery, Effect, EventSpec, Flavor, MethodSpec,
    MethodTarget, Need, OutputSpec, Repeat, Verb,
};
pub use event::{Change, DataAt, Event, SessionOn, Subscription};
pub use facts::{EndsWith, Facts};
pub use fault::{Fault, Unreadable};
pub use greeting::{LEGACY_CAPS, VERSION, offered_version, refuse_version};
pub use json::{MAX_NESTING, Record};
pub use keys::{
    Alias, BlockKey, BlockRef, CreatorGeneration, HostKey, InstanceId, KeyError, OperationId,
    Revision, RunId, SessionKey, Stamp, TabKey,
};
pub use layout::{
    Axis, LayoutNode, MAX_LAYOUT_DEPTH, Share, ShareError, Side, Split, Stack, StackError,
};
pub use message::{FieldSpec, MessageSpec};
pub use names::{AskId, CreatorName, ExternalId, FlavorName, FlavorRef, NameError, PluginId};
pub use open::{Extra, Kept, Open};
pub use party::{ActsFor, Attribution, Evidence, OutsideKind, Party, PrincipalId, Reach};
pub use record::{Block, Detached, Home, MAX_OPTIONS_BYTES, MAX_SAVED_BYTES, OnEnd, Why};
pub use request::{NewBlock, NewStack, NewTab, Op, PlaceAt, StartNow};
pub use run::{CloseTarget, Outcome, Owed, PendingClose, ProcIdentity, Run, RunState};
pub use server::{DeliveryKind, EndWhy, ToClient};
pub use session::{Attrs, Repository, Session, SessionLifetime, Tab};
pub use status::{Activity, ClientRef, InputLease, Progress, Size, SizeOwner, SizeUnit, Status};
pub use value::{
    ByteSpec, CallerToken, Data, MAX_FORMAT_BYTES, MAX_LIST, Opaque, TYPES, Text, Written,
};
pub use view::{
    Applied, BlockView, ClientLine, CreatorLine, CreatorList, Down, DownWhy, FlavorLine,
    FlavorList, HostLine, HostView, Link, Made, Match, Matches, Refusal, SessionLine, SessionView,
    ViewAt,
};

use bytes::{Bytes, BytesMut};

use crate::wire::compress;
use crate::wire::frame::{MAX_FRAME_LEN, TYPE_FRAME_COMPRESSED};
use creator::{Announce, Announced, Claim, Standing, StartSummary, Withdrawn};

json::records! {
    request Op;
    request Subscription;
    request DataAt;
    request Target;
    row Attribution;
    row Declaration;
    row FlavorRef;
    row Claim;
    row ProcIdentity;
    row Outcome;
    row Status;
    row Ask;
    row Tell;
    row TellResult;
    row Refusal;
    row Applied;
    row HostView;
    row SessionView;
    row Matches;
    row FlavorList;
    row CreatorList;
    row Event;
    row Announce;
    row Announced;
    row Withdrawn;
    row Standing;
    row StartSummary;
}

/// An answer to a form of question this build does not know goes on too.
impl Record for Open<Reply> {
    const NAME: &'static str = "Reply";
    const IS_REQUEST: bool = false;
}

/// Any message a server gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToServer {
    /// From a client.
    Client(FromClient),
    /// From a creator.
    Creator(FromCreator),
}

/// Any message a server sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromServer {
    /// To a client.
    Client(ToClient),
    /// To a creator.
    Creator(ToCreator),
}

impl ToServer {
    /// Read `frame`, exactly one whole frame. Bytes in the message share its
    /// memory.
    ///
    /// # Errors
    ///
    /// [`Unreadable`], with the request to answer.
    pub fn decode(frame: &Bytes) -> Result<Self, Unreadable> {
        let (byte, body) = whole(frame)?;
        let client = FromClient::read(frame, byte, body).map(|read| read.map(Self::Client));
        let read = client
            .or_else(|| FromCreator::read(frame, byte, body).map(|read| read.map(Self::Creator)));
        known(read, byte, body)
    }
}

impl FromServer {
    /// Read `frame`, exactly one whole frame, compressed or not. Bytes in
    /// the message share its memory.
    ///
    /// # Errors
    ///
    /// [`Unreadable`], with the request it was about.
    pub fn decode(frame: &Bytes) -> Result<Self, Unreadable> {
        let (byte, body) = whole(frame)?;
        if byte != TYPE_FRAME_COMPRESSED {
            return Self::read(frame, byte, body);
        }
        let inner = inflate(frame, body).map_err(|fault| Unreadable {
            request_id: None,
            fault,
        })?;
        let (byte, body) = whole(&inner)?;
        Self::read(&inner, byte, body)
    }

    fn read(frame: &Bytes, byte: u8, body: &[u8]) -> Result<Self, Unreadable> {
        let client = ToClient::read(frame, byte, body).map(|read| read.map(Self::Client));
        let read = client
            .or_else(|| ToCreator::read(frame, byte, body).map(|read| read.map(Self::Creator)));
        known(read, byte, body)
    }
}

fn whole(frame: &Bytes) -> Result<(u8, &[u8]), Unreadable> {
    message::open(frame).map_err(|fault| Unreadable {
        request_id: None,
        fault,
    })
}

fn known<T>(read: Option<Result<T, Fault>>, byte: u8, body: &[u8]) -> Result<T, Unreadable> {
    read.unwrap_or_else(|| Err(Fault::unknown("message", format_args!("{byte:#04x}"))))
        .map_err(|fault| message::unreadable(body, fault))
}

/// The one frame that holds `frame` compressed, as 1.x writes it. `None` when
/// that would not be smaller.
///
/// Only for a client whose `HELLO` accepts it.
#[must_use]
pub fn compress(frame: &[u8]) -> Option<BytesMut> {
    let inner = frame.get(crate::wire::LENGTH_PREFIX_LEN..)?;
    let packed = compress::deflate(inner)?;
    let length = u32::try_from(inner.len()).ok()?;
    let mut out = BytesMut::with_capacity(packed.len() + 32);
    let packed = Data(packed.into());
    let written = message::frame(&mut out, "FRAME_COMPRESSED", TYPE_FRAME_COMPRESSED, |out| {
        use value::Value as _;
        crate::caps::Compression::Deflate.as_u8().put(1, out)?;
        length.put(2, out)?;
        packed.put(3, out)
    });
    written.ok().map(|()| out)
}

/// The frame inside a compressed one.
fn inflate(frame: &Bytes, body: &[u8]) -> Result<Bytes, Fault> {
    const WHAT: &str = "FRAME_COMPRESSED";
    let damaged = |why: &str| Fault::damaged(WHAT, why);
    let (mut algorithm, mut length, mut packed) = (None, None, None);
    let mut fields = message::fields(frame, body, WHAT);
    while let Some((id, span)) = fields.next()? {
        match id {
            1 => span.once::<u8>(&mut algorithm)?,
            2 => span.once::<u32>(&mut length)?,
            3 => span.once::<Data>(&mut packed)?,
            _ => {}
        }
    }
    let (Some(algorithm), Some(length), Some(packed)) = (algorithm, length, packed) else {
        return Err(damaged("a field is missing"));
    };
    if algorithm != crate::caps::Compression::Deflate.as_u8() {
        return Err(Fault::unknown("compression", algorithm));
    }
    // Checked before anything is allocated for it.
    if !(1..=MAX_FRAME_LEN).contains(&length) {
        return Err(Fault::Long(WHAT));
    }
    let size = usize::try_from(length).map_err(|_| Fault::Long(WHAT))?;
    let inner = compress::inflate(&packed.0, size).map_err(|e| damaged(&e.to_string()))?;
    if inner.first() == Some(&TYPE_FRAME_COMPRESSED) {
        return Err(damaged("it holds another one"));
    }
    let mut whole = BytesMut::with_capacity(inner.len() + crate::wire::LENGTH_PREFIX_LEN);
    whole.extend_from_slice(&length.to_be_bytes());
    whole.extend_from_slice(&inner);
    Ok(whole.freeze())
}

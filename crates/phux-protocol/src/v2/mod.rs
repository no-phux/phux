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
//! [`ToServer::decode`]; a client uses [`FromServer::decode`]. What can't be
//! read says itself whether the connection goes on
//! ([`Unreadable::ends_connection`]) and what to answer
//! ([`Unreadable::answer`]).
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
//! | A message | `UNSUPPORTED`: as an `ERROR` with its request number, or as a message of that name when it had none |
//! | A field of a message | Skipped |
//! | A creator, flavor, format, method, reason or feature name | It is text, so it is ordinary data |
//! | A field or choice in any other record | Kept and written back ([`Extra`], [`Kept`], [`Open`]) |
//! | A field or choice in a request | Refused, because doing half of what was asked is worse. The exception is what goes into a row as it is ([`Split`], [`ActsFor::One`]), which the row then keeps |
//! | A choice the rules depend on, such as [`Home`] or [`RunState`] | Refused, wherever it is |
//! | A record over its limit, in a sound frame | Only that message is refused or skipped |
//!
//! What people type to name a block is read by [`words`], for every client
//! and for the server.
//!
//! How it grows, and what a server must do that no shape can show, is in
//! [`rules`].
//!
//! `docs/spec/wire-schema-2.json` lists every message, field and record. It
//! is generated from the declarations here.

pub mod agent;
mod ask;
pub mod client;
pub mod creator;
mod declaration;
mod digest;
mod event;
mod facts;
mod fault;
pub mod forward;
mod greeting;
pub mod host;
mod json;
mod keys;
mod layout;
mod message;
mod names;
mod open;
mod party;
mod record;
mod request;
pub mod rules;
mod run;
pub mod server;
mod session;
mod status;
pub mod terminal;
mod value;
mod view;
pub mod words;

pub use ask::{
    AnswerBy, Ask, AskForm, AskItem, AskOption, NotAWebLink, Reply, TELL, TOLD, Tell, TellResult,
    Verdict, WebLink, WhenBusy,
};
pub use client::{Act, FromClient, Hello, Hold, Target};
pub use creator::{FromCreator, ToCreator};
pub use declaration::{
    CONTRACT, ControlClass, Declaration, Delivery, Effect, EventSpec, Flavor, MethodSpec, Need,
    OutputSpec, Repeat, Verb,
};
pub use event::{Change, DataAt, Event, Looked, LookedAt, SessionOn, Subscription};
pub use facts::{EndsWith, Facts};
pub use fault::{Fault, Unreadable};
pub use greeting::{
    FOR_READER, FOR_RUN, LEGACY_CAPS, OPEN_LINK, VERSION, offered_version, refuse_version,
};
pub use json::{MAX_NESTING, Record};
pub use keys::{
    Alias, BlockKey, BlockRef, CreatorGeneration, HostKey, InstanceId, KeyError, LogId,
    OperationId, Revision, RunId, SessionKey, Stamp, TabKey,
};
pub use layout::{
    Axis, LayoutNode, MAX_LAYOUT_DEPTH, Share, ShareError, Side, Split, Stack, StackError,
};
pub use message::{FieldSpec, MessageSpec};
pub use names::{
    AskId, CreatorName, ExternalId, FlavorName, FlavorRef, NameError, PluginId, TagName,
};
pub use open::{Extra, Kept, Open};
pub use party::{
    ActsFor, Attribution, Claim, Evidence, OutsideKind, Party, PrincipalId, Reach, Role,
};
pub use record::{
    Block, Chosen, Detached, Home, MAX_BOUND_DEPTH, MAX_OPTIONS_BYTES, MAX_SAVED_BYTES, MAX_TAGS,
    OnEnd, Why,
};
pub use request::{Apart, NewBlock, NewStack, NewTab, Op, PlaceAt, StartNow};
pub use run::{
    CloseTarget, Outcome, Owed, PendingClose, PendingStop, ProcIdentity, Run, RunState, StopBy,
};
pub use server::{DeliveryKind, EndWhy, Failure, ToClient};
pub use session::{Attrs, Repository, Session, SessionLifetime, Tab};
pub use status::{
    Activity, ClientRef, InputLease, Progress, Size, SizeOwner, SizeUnit, Status, Unseen,
    UnseenWhat,
};
pub use value::{
    ByteSpec, Data, MAX_FORMAT_BYTES, MAX_LIST, Opaque, Private, Secret, TYPES, Text, TypedToken,
    Written,
};
pub use view::{
    Applied, BlockView, ClientLine, Closing, CreatorLine, CreatorList, Down, DownWhy, FlavorLine,
    FlavorList, HIDDEN_BLOCK, HostLine, HostView, Left, LeftWhy, Link, MAX_LEFT, Made, Match,
    Matches, Refusal, SessionLine, SessionView, Shown, ViewAt,
};

use bytes::{Bytes, BytesMut};

use crate::wire::compress;
use crate::wire::frame::{MAX_FRAME_LEN, TYPE_FRAME_COMPRESSED};
use creator::{
    Announce, Announced, Contributed, GoneWhy, RunAnswer, Standing, StartSummary, Withdrawn,
};

// The limits are what the largest honest one needs. A test holds the two
// largest to it: a block is never split between parts of a `SessionView`, and
// a run's open questions may have 1 MiB together (`phux_resource::creator`);
// a `Standing` is never split at all, and lists up to 4,096 runs.
//
// A limit can grow later, because a record over it costs one message and not
// the connection. See `rules`.
json::records! {
    request Op 256;
    request Subscription 256;
    request Looked 256;
    request DataAt 4;
    request Target 4;
    row Attribution 16;
    row ProcIdentity 4;
    row Outcome 16;
    row Status 16;
    row Ask 64;
    row Reply 64;
    row Refusal 64;
    row Announce 64;
    row Announced 64;
    row Withdrawn 16;
    row RunAnswer 64;
    row GoneWhy 4;
    row Contributed 4;
    row StartSummary 256;
    row Declaration 1024;
    row Standing 4096;
    row Tell 512;
    row TellResult 16;
    row Applied 1024;
    row Event 1024;
    row HostView 1024;
    row SessionView 3072;
    row Matches 1024;
    row FlavorList 1024;
    row CreatorList 2048;
}

impl Record for creator::Claim {
    const NAME: &'static str = "CreatorClaim";
    const MAX_BYTES: usize = 16 * 1024;
}

macro_rules! wrappers {
    ($($wrapper:ident $private:expr;)*) => {$(
        impl<T: Record> Record for $wrapper<T> {
            const NAME: &'static str = T::NAME;
            const MAX_BYTES: usize = T::MAX_BYTES;
            const IS_PRIVATE: bool = $private;
        }
    )*};
}
wrappers! {
    Kept T::IS_PRIVATE;
    Open T::IS_PRIVATE;
    Private true;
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
        let frame = unpacked(frame)?;
        let (byte, body) = whole(&frame)?;
        Self::read(&frame, byte, body)
    }

    fn read(frame: &Bytes, byte: u8, body: &[u8]) -> Result<Self, Unreadable> {
        let client = ToClient::read(frame, byte, body).map(|read| read.map(Self::Client));
        let read = client
            .or_else(|| ToCreator::read(frame, byte, body).map(|read| read.map(Self::Creator)));
        known(read, byte, body)
    }
}

/// `frame`, or the one inside it when it is compressed.
fn unpacked(frame: &Bytes) -> Result<Bytes, Unreadable> {
    let (byte, body) = whole(frame)?;
    if byte != TYPE_FRAME_COMPRESSED {
        return Ok(frame.clone());
    }
    inflate(frame, body).map_err(|fault| Unreadable {
        request_id: None,
        byte: None,
        fault,
    })
}

fn whole(frame: &Bytes) -> Result<(u8, &[u8]), Unreadable> {
    message::open(frame).map_err(|fault| Unreadable {
        request_id: None,
        byte: None,
        fault,
    })
}

fn known<T>(read: Option<Result<T, Fault>>, byte: u8, body: &[u8]) -> Result<T, Unreadable> {
    read.unwrap_or_else(|| Err(Fault::unknown("message", format_args!("{byte:#04x}"))))
        .map_err(|fault| message::unreadable(byte, body, fault))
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

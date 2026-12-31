//! What another protocol version must still be able to read.
//!
//! A 1.x server reads the whole of its own `HELLO` before it looks at the
//! version, so a 2.0 client sends the first five fields exactly as 1.x did.
//! A 1.x client reads `ERROR` and `DETACHED`, so those keep their bytes.

use bytes::{Bytes, BytesMut};

use super::client::Hello;
use super::fault::Fault;
use super::message::open;
use super::server::{Detached, Failed};
use super::value::Data;
use crate::Version;
use crate::wire::decode::Decoder;
use crate::wire::frame::{DetachReason, ErrorCode};
use crate::wire::ssh_origin::{SshOrigin, decode_ssh_origin};

/// The version these messages are.
pub const VERSION: Version = Version {
    major: 2,
    minor: 0,
    patch: 0,
};

/// Of `HELLO_OK`'s `features`: input `for_reader` goes in only while that
/// program reads there. A server that does not say so would pass over the field
/// and type, so it is not to be sent there.
pub const FOR_READER: &str = "for_reader";

/// Of `HELLO_OK`'s `features`: the same for the `run` that input is for.
pub const FOR_RUN: &str = "for_run";

/// Of `HELLO_OK`'s `features`: a terminal on this server takes
/// [`Asked::link`](super::terminal::Asked::link). One that does not say so
/// would pass over the link and ask a plain question.
///
/// Of `HELLO`'s `features`: this client can open a web page for the person at
/// it, and shows them the questions of every session it may see. So it can be
/// asked whichever session it shows.
/// [`ClientLine::features`](super::ClientLine::features) then says so to whoever
/// wants to ask, unless nobody at it may answer.
pub const OPEN_LINK: &str = "open_link";

/// Of `HELLO`'s `features`: this client knows
/// [`Change::Typed`](super::Change::Typed).
pub const TYPED: &str = "typed";

/// Of `HELLO_OK`'s `features`: a terminal on this server takes
/// [`Asked::many`](super::terminal::Asked::many). One that does not say so
/// would pass over it and take a single choice.
pub const ASK_MANY: &str = "ask_many";

/// Of `HELLO_OK`'s `features`: a new block may name its
/// [`Parent`](super::Parent). A server that does not say so would pass over it.
pub const PARENT: &str = "parent";

const HELLO: u8 = 0x01;

/// The 1.x capability record in every 2.0 `HELLO`: what a 1.x client that
/// can do nothing special sent. Bytes, not today's encoder, so a change to
/// the 1.x code can't reach it.
///
/// True color, the first layer, no images, keyboard protocol or links, raw output, no
/// palette, no bootstrap profile, codec or feature, then the 1.x default
/// payload limits.
pub const LEGACY_CAPS: [u8; 28] = [
    0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, // display
    0x00, // profiles
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // codecs
    0x00, 0x00, 0x00, 0x00, // codec features
    0x00, 0x04, 0x00, 0x00, // largest chunk
    0x00, 0x10, 0x00, 0x00, // largest history page
];

impl Hello {
    /// A greeting from `client_name` with nothing optional.
    #[must_use]
    pub fn new(client_name: impl Into<String>) -> Self {
        Self {
            client_name: client_name.into(),
            major: VERSION.major,
            minor: VERSION.minor,
            patch: VERSION.patch,
            legacy: Data(Bytes::from_static(&LEGACY_CAPS)),
            compression: None,
            ssh_origin: None,
            quic_streams: None,
            platform: None,
            typed_resume: None,
            shared: None,
            features: None,
            max_chunk_bytes: None,
            only_looks: None,
            within: None,
        }
    }

    /// The connection `phux stdio-bridge` came over. One that can't be read
    /// is none, never a reason to refuse the greeting.
    #[must_use]
    pub fn ssh_origin(&self) -> Option<SshOrigin> {
        decode_ssh_origin(&self.ssh_origin.as_ref()?.0)
    }
}

/// The version a `HELLO` offers, read before anything else in it. `None`
/// when `frame` is another message.
///
/// A peer of another major version may have changed every other field, so
/// check this first and answer with [`refuse_version`].
///
/// # Errors
///
/// [`Fault`] when `frame` is a `HELLO` that names no version.
pub fn offered_version(frame: &Bytes) -> Result<Option<Version>, Fault> {
    let (byte, body) = open(frame)?;
    if byte != HELLO {
        return Ok(None);
    }
    let mut parts = [None; 3];
    let mut dec = Decoder::new(body);
    while let Some((id, value)) = dec.read_field().map_err(|_| Fault::Short("HELLO"))? {
        let part = usize::try_from(id).ok().and_then(|id| id.checked_sub(2));
        if let Some(part) = part.and_then(|part| parts.get_mut(part)) {
            *part = value.try_into().ok().map(u16::from_be_bytes);
        }
    }
    let [major, minor, patch] = parts;
    let major = major.ok_or(Fault::Missing {
        message: "HELLO",
        field: "major",
    })?;
    Ok(Some(Version {
        major,
        minor: minor.unwrap_or_default(),
        patch: patch.unwrap_or_default(),
    }))
}

/// Append the two messages that turn away a client of another major version,
/// after which the connection ends. Every version can read them.
///
/// # Errors
///
/// None in practice; the signature is that of every encoder.
pub fn refuse_version(offered: Version, out: &mut BytesMut) -> Result<(), Fault> {
    let Version {
        major,
        minor,
        patch,
    } = offered;
    let remedy = if major < VERSION.major {
        "update phux there; a program started before an update keeps the old \
         version until it is started again"
    } else {
        "update the phux server"
    };
    let message = format!(
        "incompatible protocol: client offered {major}.{minor}.{patch}, server requires {}.x; \
         {remedy}",
        VERSION.major,
    );
    Failed {
        request_id: None,
        code: ErrorCode::VersionIncompatible,
        message,
        refusal: None,
        outcome: None,
        operation: None,
    }
    .encode(out)?;
    Detached {
        reason: Some(DetachReason::ProtocolError.as_wire()),
        message: None,
    }
    .encode(out)
}

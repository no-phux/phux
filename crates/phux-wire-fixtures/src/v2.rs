//! One full sample of everything protocol 2 can carry.
//!
//! [`messages`] sets every field of every message, and [`records`] every
//! field and choice of every record inside one. The tests here hold both to
//! the schema, so a new field without a sample fails. Client tests can take
//! a message from them and change what they care about.

use bytes::{Bytes, BytesMut};
use phux_protocol::v2::{
    BlockKey, BlockRef, FromClient, FromCreator, FromServer, HostKey, MessageSpec, Record,
    SessionKey, TabKey, ToClient, ToCreator, ToServer, Unreadable, Written,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

mod blocks;
mod client;
mod creator;
mod live;
mod server;

/// This host.
pub const HOST: HostKey = HostKey::from_bytes([0xAA; 16]);
/// Another host.
pub const FAR: HostKey = HostKey::from_bytes([0xBB; 16]);

/// Block `n`.
#[must_use]
pub const fn block(n: u8) -> BlockKey {
    BlockKey::from_bytes([n; 16])
}

/// Block `n` on this host.
#[must_use]
pub const fn here(n: u8) -> BlockRef {
    BlockRef {
        host: HOST,
        block: block(n),
    }
}

/// Tab `n`.
#[must_use]
pub const fn tab(n: u8) -> TabKey {
    TabKey::from_bytes([n; 16])
}

/// Session `n`.
#[must_use]
pub const fn session(n: u8) -> SessionKey {
    SessionKey::from_bytes([n; 16])
}

/// One message, whoever sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sample {
    /// To the server.
    Up(ToServer),
    /// From it.
    Down(FromServer),
}

impl Sample {
    /// Its schema row.
    #[must_use]
    pub const fn spec(&self) -> MessageSpec {
        match self {
            Self::Up(ToServer::Client(message)) => message.spec(),
            Self::Up(ToServer::Creator(message)) => message.spec(),
            Self::Down(FromServer::Client(message)) => message.spec(),
            Self::Down(FromServer::Creator(message)) => message.spec(),
        }
    }

    /// Its name in the schema.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.spec().name
    }

    /// It as one frame.
    ///
    /// # Panics
    ///
    /// When it is over a limit, which no sample is.
    #[must_use]
    pub fn frame(&self) -> Bytes {
        let mut out = BytesMut::new();
        match self {
            Self::Up(ToServer::Client(message)) => message.encode(&mut out),
            Self::Up(ToServer::Creator(message)) => message.encode(&mut out),
            Self::Down(FromServer::Client(message)) => message.encode(&mut out),
            Self::Down(FromServer::Creator(message)) => message.encode(&mut out),
        }
        .unwrap_or_else(|fault| panic!("{}: {fault}", self.name()));
        out.freeze()
    }

    /// What `frame` reads as, sent the way this one was.
    ///
    /// # Errors
    ///
    /// [`Unreadable`] when it can't be read.
    pub fn try_read_like(&self, frame: &Bytes) -> Result<Self, Unreadable> {
        match self {
            Self::Up(_) => ToServer::decode(frame).map(Self::Up),
            Self::Down(_) => FromServer::decode(frame).map(Self::Down),
        }
    }

    /// [`Self::try_read_like`] for a frame that must be good.
    ///
    /// # Panics
    ///
    /// When it can't be read.
    #[must_use]
    pub fn read_like(&self, frame: &Bytes) -> Self {
        let read = self.try_read_like(frame);
        read.unwrap_or_else(|e| panic!("{}: {e}", self.name()))
    }
}

impl From<FromClient> for Sample {
    fn from(message: FromClient) -> Self {
        Self::Up(ToServer::Client(message))
    }
}

impl From<FromCreator> for Sample {
    fn from(message: FromCreator) -> Self {
        Self::Up(ToServer::Creator(message))
    }
}

impl From<ToClient> for Sample {
    fn from(message: ToClient) -> Self {
        Self::Down(FromServer::Client(message))
    }
}

impl From<ToCreator> for Sample {
    fn from(message: ToCreator) -> Self {
        Self::Down(FromServer::Creator(message))
    }
}

/// Every message once, with every field set.
#[must_use]
pub fn messages() -> Vec<Sample> {
    let up = client::messages().into_iter().map(Sample::from);
    let up = up.chain(creator::from().into_iter().map(Sample::from));
    let down = server::messages().into_iter().map(Sample::from);
    let down = down.chain(creator::to().into_iter().map(Sample::from));
    up.chain(down).collect()
}

/// Every record, by its name in the schema: enough samples of each that all
/// of its fields and choices are in one of them.
#[must_use]
pub fn records() -> Vec<(&'static str, Vec<Value>)> {
    let mut all = blocks::records();
    all.extend(live::records());
    all.extend(creator::records());
    all
}

/// Samples of the record called `name`.
///
/// # Panics
///
/// When there is no such record.
#[must_use]
pub fn record(name: &str) -> Vec<Value> {
    let found = records().into_iter().find(|(record, _)| *record == name);
    found.unwrap_or_else(|| panic!("no record {name}")).1
}

/// The `n`th sample of the record called `name`.
///
/// # Panics
///
/// When there is no such sample, or it is not a `T`.
#[must_use]
pub fn sample<T: DeserializeOwned>(name: &str, n: usize) -> T {
    let mut samples = record(name);
    read(samples.swap_remove(n))
}

/// A record in a message that passes it on unread.
fn written<T: Record>(record: Value) -> Written<T> {
    Written::new(&read(record)).unwrap_or_else(|fault| panic!("{fault}"))
}

fn read<T: DeserializeOwned>(value: Value) -> T {
    let text = value.to_string();
    serde_json::from_value(value).unwrap_or_else(|e| panic!("{e}: {text}"))
}

//! How one field's value is written. Fixed widths are exact and big-endian.

use std::fmt;
use std::marker::PhantomData;

use bytes::{Bytes, BytesMut};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::fault::Fault;
use super::json::{self, Record};
use super::keys::{
    BlockKey, BlockRef, CreatorGeneration, HostKey, InstanceId, LogId, OperationId, RunId,
    SessionKey, Stamp, TabKey,
};
use super::names::{AskId, CreatorName, ExternalId, FlavorName};
use crate::caps::CompressionSet;
use crate::ids::StreamId;
use crate::wire::encode::Encoder;
use crate::wire::frame::ErrorCode;

/// Longest format name, in bytes.
pub const MAX_FORMAT_BYTES: usize = 128;
/// Most entries in a `list`.
pub const MAX_LIST: usize = 1024;

/// A one-byte choice's schema row.
#[derive(Debug, Clone, Copy)]
pub struct ByteSpec {
    /// Its name.
    pub name: &'static str,
    /// Each choice: its name, its byte and what it means.
    pub choices: &'static [(&'static str, u8, &'static str)],
}

/// What each type name in the schema means. A name not here is a one-byte
/// choice ([`ByteSpec`]) or a record: JSON.
pub const TYPES: &[(&str, &str)] = &[
    ("u8", "1 byte"),
    ("flag", "1 byte: 0 or 1"),
    ("u16", "2 bytes"),
    ("ErrorCode", "2 bytes: the codes of 1.x, kept"),
    ("u32", "4 bytes"),
    ("i32", "4 bytes, two's complement"),
    ("u64", "8 bytes"),
    ("stream", "8 bytes, never zero"),
    ("key", "16 bytes"),
    ("keys", "16 bytes for each entry"),
    ("secret", "32 bytes"),
    ("block", "32 bytes: the host's key, then the block's key"),
    ("text", "UTF-8, with no length of its own"),
    ("data", "bytes, with no length of their own"),
    (
        "opaque",
        "u16 length and UTF-8 format name, then the creator's bytes",
    ),
    ("list", "for each entry: u16 length, then UTF-8"),
    (
        "opaques",
        "for each entry: u32 length, then an `opaque` of that length",
    ),
    (
        "size",
        "u32 width, u32 height, u16 cell width, u16 cell height (both 0 when not known), then the unit: `none`, `cells`, `pixels` or another word",
    ),
];

/// One field's bytes, still inside the frame that carried them.
#[derive(Clone, Copy)]
pub(super) struct Span<'a> {
    frame: &'a Bytes,
    bytes: &'a [u8],
    name: &'static str,
}

impl<'a> Span<'a> {
    pub(super) const fn new(frame: &'a Bytes, bytes: &'a [u8], name: &'static str) -> Self {
        Self { frame, bytes, name }
    }

    pub(super) const fn named(self, name: &'static str) -> Self {
        Self { name, ..self }
    }

    /// Read into `slot`, which nothing may have filled yet.
    pub(super) fn once<V: Value>(self, slot: &mut Option<V>) -> Result<(), Fault> {
        if slot.is_some() {
            return Err(self.damaged("it is there twice"));
        }
        *slot = Some(V::take(self)?);
        Ok(())
    }

    /// The bytes, sharing the frame's memory.
    fn share(self) -> Bytes {
        self.frame.slice_ref(self.bytes)
    }

    pub(super) fn exact<const N: usize>(self) -> Result<[u8; N], Fault> {
        let bytes = self.bytes.try_into();
        bytes.map_err(|_| self.damaged(format!("{} bytes, not {N}", self.bytes.len())))
    }

    pub(super) fn text(self) -> Result<&'a str, Fault> {
        std::str::from_utf8(self.bytes).map_err(|e| self.damaged(e.to_string()))
    }

    /// Cut `length` bytes off the front.
    const fn cut(&mut self, length: usize) -> Result<Self, Fault> {
        let Some((front, rest)) = self.bytes.split_at_checked(length) else {
            return Err(Fault::Short(self.name));
        };
        self.bytes = rest;
        Ok(Self {
            bytes: front,
            ..*self
        })
    }

    pub(super) fn cut_exact<const N: usize>(&mut self) -> Result<[u8; N], Fault> {
        self.cut(N)?.exact()
    }

    pub(super) fn damaged(self, why: impl Into<String>) -> Fault {
        Fault::damaged(self.name, why)
    }
}

/// A value that fills one field.
pub(super) trait Value: Sized {
    /// Its name in [`TYPES`], or its record's name.
    const TYPE: &'static str;

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault>;

    fn take(span: Span<'_>) -> Result<Self, Fault>;
}

fn field(id: u32, value: &[u8], out: &mut BytesMut) {
    Encoder::new(out).write_field(id, value);
}

macro_rules! integers {
    ($($ty:ty = $name:literal;)*) => {$(
        impl Value for $ty {
            const TYPE: &'static str = $name;

            fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
                field(id, &self.to_be_bytes(), out);
                Ok(())
            }

            fn take(span: Span<'_>) -> Result<Self, Fault> {
                span.exact().map(<$ty>::from_be_bytes)
            }
        }
    )*};
}
integers! {
    u8 = "u8";
    u16 = "u16";
    u32 = "u32";
    i32 = "i32";
    u64 = "u64";
}

/// A type carried as another one, with a way each direction.
macro_rules! carried {
    ($($ty:ty as $raw:ty, $name:literal, $to:expr, $from:expr;)*) => {$(
        impl Value for $ty {
            const TYPE: &'static str = $name;

            fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
                let to: fn(&$ty) -> $raw = $to;
                to(self).put(id, out)
            }

            fn take(span: Span<'_>) -> Result<Self, Fault> {
                let from: fn($raw) -> Option<$ty> = $from;
                <$raw>::take(span).and_then(|raw| {
                    from(raw).ok_or_else(|| span.damaged("no such value"))
                })
            }
        }
    )*};
}
carried! {
    bool as u8, "flag", |v| u8::from(*v), |raw| (raw < 2).then_some(raw == 1);
    StreamId as u64, "stream", |v| v.get(), Self::new;
    RunId as u64, "u64", |v| v.0, |raw| Some(Self(raw));
    CreatorGeneration as u64, "u64", |v| v.0, |raw| Some(Self(raw));
    Stamp as u64, "u64", |v| v.0, |raw| Some(Self(raw));
    ErrorCode as u16, "ErrorCode", |v| v.as_wire(), |raw| Some(Self::from_wire_or_unknown(raw));
    CompressionSet as u8, "u8", |v| v.bits(), |raw| Some(Self::from_bits(raw));
}

macro_rules! keys {
    ($($ty:ident)*) => {$(
        impl Value for $ty {
            const TYPE: &'static str = "key";

            fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
                field(id, self.as_bytes(), out);
                Ok(())
            }

            fn take(span: Span<'_>) -> Result<Self, Fault> {
                span.exact().map(Self::from_bytes)
            }
        }
    )*};
}
keys! { HostKey SessionKey TabKey BlockKey OperationId InstanceId LogId }

impl Value for TypedToken {
    const TYPE: &'static str = "key";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        field(id, &self.0, out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        span.exact().map(Self)
    }
}

/// A secret the server issued. Never printed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Secret(pub [u8; 32]);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// Names one connection's typing, and lets another go on with it. Never
/// printed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TypedToken(pub [u8; 16]);

impl fmt::Debug for TypedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TypedToken(..)")
    }
}

/// A record whose content is never printed, and never repeated in an error:
/// it may be a password someone typed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(transparent)]
pub struct Private<T>(pub T);

impl<T: Record> fmt::Debug for Private<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Private({})", T::NAME)
    }
}

impl Value for Secret {
    const TYPE: &'static str = "secret";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        field(id, &self.0, out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        span.exact().map(Self)
    }
}

impl Value for BlockRef {
    const TYPE: &'static str = "block";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        let mut bytes = [0; 32];
        bytes[..16].copy_from_slice(self.host.as_bytes());
        bytes[16..].copy_from_slice(self.block.as_bytes());
        field(id, &bytes, out);
        Ok(())
    }

    fn take(mut span: Span<'_>) -> Result<Self, Fault> {
        Ok(Self {
            host: HostKey::from_bytes(span.cut_exact()?),
            block: BlockKey::from_bytes(span.exact()?),
        })
    }
}

macro_rules! names {
    ($($ty:ident)*) => {$(
        impl Value for $ty {
            const TYPE: &'static str = "text";

            fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
                field(id, self.as_str().as_bytes(), out);
                Ok(())
            }

            fn take(span: Span<'_>) -> Result<Self, Fault> {
                Self::new(span.text()?).map_err(|e| span.damaged(e.to_string()))
            }
        }
    )*};
}
names! { AskId CreatorName ExternalId FlavorName }

impl Value for String {
    const TYPE: &'static str = "text";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        field(id, self.as_bytes(), out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        span.text().map(str::to_owned)
    }
}

/// Text that shares its frame's memory, for messages sent often.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Text(Bytes);

impl Text {
    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // Checked where it was made, so this never takes the default.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self(Bytes::copy_from_slice(text.as_bytes()))
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl Value for Text {
    const TYPE: &'static str = "text";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        field(id, &self.0, out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        span.text()?;
        Ok(Self(span.share()))
    }
}

/// Bytes phux passes on and never reads. Prints only its size: it may be
/// what someone typed.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Data(pub Bytes);

impl fmt::Debug for Data {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Data({} bytes)", self.0.len())
    }
}

impl Value for Data {
    const TYPE: &'static str = "data";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        field(id, &self.0, out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        Ok(Self(span.share()))
    }
}

/// Bytes a creator owns, and the format it gave them, such as
/// `terminal.launch/1`. Prints only its size: options hold environment
/// values.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Opaque {
    /// The creator's own format name and version: 1 to 128 bytes.
    pub format: Text,
    /// The bytes.
    pub bytes: Bytes,
}

impl Opaque {
    /// `bytes` in `format`.
    #[must_use]
    pub fn new(format: &str, bytes: impl Into<Bytes>) -> Self {
        Self {
            format: format.into(),
            bytes: bytes.into(),
        }
    }

    fn write(&self, name: &'static str, out: &mut BytesMut) -> Result<(), Fault> {
        if self.format.0.is_empty() || self.format.0.len() > MAX_FORMAT_BYTES {
            return Err(Fault::damaged(name, "its format is 1 to 128 bytes"));
        }
        write_short(&self.format.0, name, out)?;
        out.extend_from_slice(&self.bytes);
        Ok(())
    }
}

impl fmt::Debug for Opaque {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Opaque({}, {} bytes)",
            self.format.as_str(),
            self.bytes.len()
        )
    }
}

impl Value for Opaque {
    const TYPE: &'static str = "opaque";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        let mut value = BytesMut::with_capacity(2 + self.format.0.len() + self.bytes.len());
        self.write("an opaque value", &mut value)?;
        field(id, &value, out);
        Ok(())
    }

    fn take(mut span: Span<'_>) -> Result<Self, Fault> {
        let format = read_short(&mut span)?;
        if format.bytes.is_empty() || format.bytes.len() > MAX_FORMAT_BYTES {
            return Err(span.damaged("its format is 1 to 128 bytes"));
        }
        Ok(Self {
            format: Text::take(format)?,
            bytes: span.share(),
        })
    }
}

/// Boxed where most messages have none, so that they stay small.
impl Value for Box<Opaque> {
    const TYPE: &'static str = Opaque::TYPE;

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        (**self).put(id, out)
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        Opaque::take(span).map(Self::new)
    }
}

fn write_short(bytes: &[u8], name: &'static str, out: &mut BytesMut) -> Result<(), Fault> {
    let length = u16::try_from(bytes.len()).map_err(|_| Fault::Long(name))?;
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

fn read_short<'a>(span: &mut Span<'a>) -> Result<Span<'a>, Fault> {
    let length = u16::from_be_bytes(span.cut_exact()?);
    span.cut(usize::from(length))
}

/// Every entry of a list field, each read by `entry`.
fn entries<'a, T>(
    mut span: Span<'a>,
    entry: impl Fn(&mut Span<'a>) -> Result<T, Fault>,
) -> Result<Vec<T>, Fault> {
    let mut list = Vec::new();
    while !span.bytes.is_empty() {
        if list.len() == MAX_LIST {
            return Err(Fault::Long(span.name));
        }
        list.push(entry(&mut span)?);
    }
    Ok(list)
}

const fn check_count<T>(list: &[T], name: &'static str) -> Result<(), Fault> {
    if list.len() > MAX_LIST {
        return Err(Fault::Long(name));
    }
    Ok(())
}

/// Blocks, one key after another.
impl Value for Vec<BlockKey> {
    const TYPE: &'static str = "keys";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        check_count(self, "a list")?;
        let bytes: Vec<u8> = self.iter().flat_map(|key| *key.as_bytes()).collect();
        field(id, &bytes, out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        entries(span, |span| span.cut_exact().map(BlockKey::from_bytes))
    }
}

/// Short names: formats, features.
impl Value for Vec<String> {
    const TYPE: &'static str = "list";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        check_count(self, "a list")?;
        let mut value = BytesMut::new();
        for text in self {
            write_short(text.as_bytes(), "a list entry", &mut value)?;
        }
        field(id, &value, out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        entries(span, |span| read_short(span)?.text().map(str::to_owned))
    }
}

impl Value for Vec<Opaque> {
    const TYPE: &'static str = "opaques";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        check_count(self, "a list")?;
        let mut value = BytesMut::new();
        for opaque in self {
            let mut entry = BytesMut::new();
            opaque.write("a list entry", &mut entry)?;
            let length = u32::try_from(entry.len()).map_err(|_| Fault::Long("a list entry"))?;
            value.extend_from_slice(&length.to_be_bytes());
            value.extend_from_slice(&entry);
        }
        field(id, &value, out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        entries(span, |span| {
            let length = u32::from_be_bytes(span.cut_exact()?);
            let length = usize::try_from(length).map_err(|_| Fault::Long(span.name))?;
            Opaque::take(span.cut(length)?)
        })
    }
}

/// A record passed on as it was written, and read only when asked. The
/// message around it is good even when part of the record is not.
#[derive(Clone, PartialEq, Eq)]
pub struct Written<T> {
    text: Bytes,
    of: PhantomData<fn() -> T>,
}

impl<T: Record> Written<T> {
    /// `record`, written out.
    ///
    /// # Errors
    ///
    /// [`Fault`] when it is over its limit.
    pub fn new(record: &T) -> Result<Self, Fault> {
        Self::of_same(record)
    }

    /// `record`, written out, which is no `T` and has the same JSON. A
    /// server keeps its rows in types of their own, and one it only passes on
    /// need not become a `T` first.
    ///
    /// # Errors
    ///
    /// [`Fault`] when it is over the limit of a `T`.
    pub fn of_same(record: &impl Serialize) -> Result<Self, Fault> {
        json::write::<T>(record).map(|text| Self {
            text: text.into(),
            of: PhantomData,
        })
    }

    /// The JSON text.
    #[must_use]
    pub const fn text(&self) -> &Bytes {
        &self.text
    }

    /// The record.
    ///
    /// # Errors
    ///
    /// [`Fault`] when it is damaged, or holds a value this build does not
    /// know where that matters.
    pub fn read(&self) -> Result<T, Fault> {
        json::read(&self.text)
    }
}

impl<T: Record> fmt::Debug for Written<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Written({}, {} bytes)", T::NAME, self.text.len())
    }
}

impl<T: Record> Value for Written<T> {
    const TYPE: &'static str = T::NAME;

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        field(id, &self.text, out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        json::check::<T>(span.bytes)?;
        Ok(Self {
            text: span.share(),
            of: PhantomData,
        })
    }
}

/// Boxed, so a message is small whatever its record holds.
impl<T: Record> Value for Box<T> {
    const TYPE: &'static str = T::NAME;

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        field(id, &json::write::<T>(&**self)?, out);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        json::read(span.bytes).map(Self::new)
    }
}

/// Declare a `u8` choice that may grow: a value this build does not know
/// keeps its number.
macro_rules! open_byte {
    ($(#[$meta:meta])* pub enum $name:ident {
        $($(#[doc = $doc:literal])* $variant:ident = $raw:literal,)*
    }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $( $(#[doc = $doc])* $variant, )*
            /// One this build does not know.
            Other(u8),
        }

        impl $name {
            /// Its schema row.
            pub const SPEC: $crate::v2::ByteSpec = $crate::v2::ByteSpec {
                name: stringify!($name),
                choices: &[$((stringify!($variant), $raw, concat!($($doc),*))),*],
            };
        }

        impl $crate::v2::value::Value for $name {
            const TYPE: &'static str = stringify!($name);

            fn put(&self, id: u32, out: &mut ::bytes::BytesMut) -> Result<(), $crate::v2::Fault> {
                let raw: u8 = match self {
                    $( Self::$variant => $raw, )*
                    Self::Other(raw) => *raw,
                };
                raw.put(id, out)
            }

            fn take(span: $crate::v2::value::Span<'_>) -> Result<Self, $crate::v2::Fault> {
                Ok(match u8::take(span)? {
                    $( $raw => Self::$variant, )*
                    raw => Self::Other(raw),
                })
            }
        }
    };
}
pub(super) use open_byte;

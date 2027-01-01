//! One declaration per message: its struct, its bytes and its schema row.
//!
//! A frame is what 1.x sends: `u32` length, type byte, then fields of `id ||
//! 4 || length || value`. Four field ids mean one thing in every message
//! below, so a hub can route a frame without knowing the message:
//!
//! | Id | Meaning |
//! | --- | --- |
//! | 1 | The request this asks or answers (`u32`) |
//! | 2 | The view's stream number (`u64`) |
//! | 3 | Which attached caller speaks (`u32`) |
//! | 15 | Who asked another host for it (`Attribution`). Only what a client sends has it; from anyone else it stays unused |
//!
//! `HELLO`, `HELLO_OK`, `PING`, `PONG`, `DETACH` and `DETACHED` keep their
//! 1.x ids instead, and so do fields 2 and 3 of `ERROR`.

use bytes::{Bytes, BytesMut};

use super::fault::{Fault, Unreadable};
use super::value::{Span, Value};
use crate::wire::decode::Decoder;
use crate::wire::frame::MAX_FRAME_LEN;
use crate::wire::framing::{LENGTH_PREFIX_LEN, check_frame};

/// Id of the request field.
pub(super) const FIELD_REQUEST: u32 = 1;

/// One message's schema row.
#[derive(Debug, Clone, Copy)]
pub struct MessageSpec {
    /// Its name, such as `VIEW_OPEN`.
    pub name: &'static str,
    /// What the code calls it, such as `ViewOpen`.
    pub rust: &'static str,
    /// Its type byte. The high bit is set exactly when the server sends it.
    pub byte: u8,
    /// The message that answers it, or empty. Any request may get `ERROR`
    /// instead.
    pub answer: &'static str,
    /// What it is for.
    pub doc: &'static str,
    /// Its fields.
    pub fields: &'static [FieldSpec],
}

/// One field's schema row.
#[derive(Debug, Clone, Copy)]
pub struct FieldSpec {
    /// Its id, never reused.
    pub id: u32,
    /// Its name.
    pub name: &'static str,
    /// How its value is written ([`super::TYPES`]), or its record's name.
    pub ty: &'static str,
    /// What the code holds it in, such as `Option<SessionKey>`.
    pub rust: &'static str,
    /// Whether a message without it is refused.
    pub required: bool,
    /// What it means.
    pub doc: &'static str,
}

/// Something a message field may be declared as: a value, or an `Option` of
/// one.
pub(super) trait Slot: Sized {
    type Value: Value;
    const REQUIRED: bool;

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault>;

    fn finish(
        read: Option<Self::Value>,
        message: &'static str,
        field: &'static str,
    ) -> Result<Self, Fault>;
}

impl<V: Value> Slot for V {
    type Value = V;
    const REQUIRED: bool = true;

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        Value::put(self, id, out)
    }

    fn finish(read: Option<V>, message: &'static str, field: &'static str) -> Result<Self, Fault> {
        read.ok_or(Fault::Missing { message, field })
    }
}

impl<V: Value> Slot for Option<V> {
    type Value = V;
    const REQUIRED: bool = false;

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        self.as_ref().map_or(Ok(()), |value| value.put(id, out))
    }

    fn finish(read: Self, _: &'static str, _: &'static str) -> Result<Self, Fault> {
        Ok(read)
    }
}

/// Reads one frame's fields.
pub(super) struct Fields<'a> {
    frame: &'a Bytes,
    message: &'static str,
    dec: Decoder<'a>,
}

impl<'a> Fields<'a> {
    pub(super) fn next(&mut self) -> Result<Option<(u32, Span<'a>)>, Fault> {
        let field = self.dec.read_field();
        let field = field.map_err(|_| Fault::Short(self.message))?;
        Ok(field.map(|(id, bytes)| (id, Span::new(self.frame, bytes, self.message))))
    }
}

/// The type byte and body of `frame`, which must be exactly one whole frame.
pub(super) fn open(frame: &Bytes) -> Result<(u8, &[u8]), Fault> {
    check_frame(frame).map_err(|e| Fault::damaged("a frame", e.to_string()))?;
    let body = &frame[LENGTH_PREFIX_LEN..];
    Ok((body[0], &body[1..]))
}

pub(super) const fn fields<'a>(
    frame: &'a Bytes,
    body: &'a [u8],
    message: &'static str,
) -> Fields<'a> {
    Fields {
        frame,
        message,
        dec: Decoder::new(body),
    }
}

/// Write one frame around what `body` writes. On a fault `out` is as it was.
pub(super) fn frame(
    out: &mut BytesMut,
    message: &'static str,
    byte: u8,
    body: impl FnOnce(&mut BytesMut) -> Result<(), Fault>,
) -> Result<(), Fault> {
    let start = out.len();
    out.extend_from_slice(&[0, 0, 0, 0, byte]);
    let length = body(out).and_then(|()| {
        let length = u32::try_from(out.len() - start - LENGTH_PREFIX_LEN);
        let length = length.ok().filter(|length| *length <= MAX_FRAME_LEN);
        length.ok_or(Fault::Long(message))
    });
    match length {
        Ok(length) => {
            out[start..start + LENGTH_PREFIX_LEN].copy_from_slice(&length.to_be_bytes());
            Ok(())
        }
        Err(fault) => {
            out.truncate(start);
            Err(fault)
        }
    }
}

/// Whether a message is about its connection and nothing else. These keep
/// their 1.x fields, so the shared ids mean other things in them.
pub(super) const fn is_greeting(byte: u8) -> bool {
    matches!(byte, 0x01 | 0x03 | 0x7F | 0x80 | 0x82 | 0xFF)
}

/// `fault` in a frame whose request can still be read.
pub(super) fn unreadable(byte: u8, body: &[u8], fault: Fault) -> Unreadable {
    if is_greeting(byte) {
        return Unreadable {
            request_id: None,
            byte: Some(byte),
            fault,
        };
    }
    let mut dec = Decoder::new(body);
    let mut request_id = None;
    while let Ok(Some((id, value))) = dec.read_field() {
        if id == FIELD_REQUEST {
            request_id = value.try_into().ok().map(u32::from_be_bytes);
            break;
        }
    }
    Unreadable {
        request_id,
        byte: Some(byte),
        fault,
    }
}

/// Declare a set of messages that travel one way.
///
/// Each reads `/// doc` `Struct = byte "NAME" [=> "ANSWER"] { /// doc field:
/// Type = id, }`. A `Type` of `Option<_>` is a field a sender may leave out.
macro_rules! messages {
    (
        $(#[$set_meta:meta])*
        pub enum $set:ident {
            $(
                $(#[doc = $doc:literal])*
                $name:ident = $byte:literal $wire:literal $(=> $answer:literal)? {
                    $(
                        $(#[doc = $field_doc:literal])*
                        $field:ident: $ty:ty = $id:literal,
                    )*
                }
            )*
        }
    ) => {
        $(
            $(#[doc = $doc])*
            #[derive(Debug, Clone, PartialEq, Eq)]
            pub struct $name {
                $( $(#[doc = $field_doc])* pub $field: $ty, )*
            }

            impl $name {
                /// Its schema row.
                pub const SPEC: $crate::v2::message::MessageSpec =
                    $crate::v2::message::MessageSpec {
                        name: $wire,
                        rust: stringify!($name),
                        byte: $byte,
                        answer: concat!($($answer)?),
                        doc: concat!($($doc),*),
                        fields: &[$(
                            $crate::v2::message::FieldSpec {
                                id: $id,
                                name: stringify!($field),
                                ty: <<$ty as $crate::v2::message::Slot>::Value
                                    as $crate::v2::value::Value>::TYPE,
                                rust: stringify!($ty),
                                required: <$ty as $crate::v2::message::Slot>::REQUIRED,
                                doc: concat!($($field_doc),*),
                            },
                        )*],
                    };

                /// Append it to `out` as one frame.
                ///
                /// # Errors
                ///
                /// [`Fault`](crate::v2::Fault) when a value is over its limit.
                /// `out` is then as it was.
                pub fn encode(
                    &self,
                    out: &mut ::bytes::BytesMut,
                ) -> Result<(), $crate::v2::Fault> {
                    $crate::v2::message::frame(out, $wire, $byte, |_out| {
                        $( $crate::v2::message::Slot::put(&self.$field, $id, _out)?; )*
                        Ok(())
                    })
                }

                fn read(
                    frame: &::bytes::Bytes,
                    body: &[u8],
                ) -> Result<Self, $crate::v2::Fault> {
                    $( let mut $field = None; )*
                    let mut fields = $crate::v2::message::fields(frame, body, $wire);
                    while let Some((id, _span)) = fields.next()? {
                        match id {
                            $( $id => _span.named(concat!($wire, ".", stringify!($field)))
                                .once(&mut $field)?, )*
                            _ => {}
                        }
                    }
                    Ok(Self {
                        $( $field: <$ty as $crate::v2::message::Slot>::finish(
                            $field, $wire, stringify!($field),
                        )?, )*
                    })
                }
            }

            impl From<$name> for $set {
                fn from(message: $name) -> Self {
                    Self::$name(message)
                }
            }
        )*

        $(#[$set_meta])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub enum $set {
            $( $(#[doc = $doc])* $name($name), )*
        }

        impl $set {
            /// Every message in the set.
            pub const SPECS: &'static [$crate::v2::message::MessageSpec] = &[$($name::SPEC),*];

            /// Its schema row.
            #[must_use]
            pub const fn spec(&self) -> $crate::v2::message::MessageSpec {
                match self { $( Self::$name(_) => $name::SPEC, )* }
            }

            /// Append it to `out` as one frame.
            ///
            /// # Errors
            ///
            /// [`Fault`](crate::v2::Fault) when a value is over its limit. `out`
            /// is then as it was.
            pub fn encode(&self, out: &mut ::bytes::BytesMut) -> Result<(), $crate::v2::Fault> {
                match self { $( Self::$name(message) => message.encode(out), )* }
            }

            /// Read `body`, the fields of a `byte` message in `frame`. `None`
            /// when the set has no such message.
            pub(in crate::v2) fn read(
                frame: &::bytes::Bytes,
                byte: u8,
                body: &[u8],
            ) -> Option<Result<Self, $crate::v2::Fault>> {
                match byte {
                    $( $byte => Some($name::read(frame, body).map(Self::$name)), )*
                    _ => None,
                }
            }
        }
    };
}
pub(super) use messages;

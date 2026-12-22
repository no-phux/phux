//! How a hub passes messages on.
//!
//! Only what means something on one connection alone changes: the numbers of
//! the request and the stream, and who speaks. Everything else goes on byte
//! for byte, fields and values this build does not know included.
//!
//! One connection to another host carries what many clients send, and damage
//! ends a connection. So nothing goes on that this build could not read
//! whole, and [`Passing`] is the only way to pass something on. A message
//! this build does not know does not go on either: it may hold a name that
//! only a hub may write.

use bytes::{Bytes, BytesMut};

use super::fault::{Fault, Unreadable};
use super::json;
use super::message::{
    FIELD_ASKED_BY, FIELD_CALLER, FIELD_REQUEST, FIELD_STREAM, frame, is_greeting, open,
};
use super::party::Attribution;
use super::{FromServer, ToServer, unpacked};
use crate::ids::StreamId;
use crate::wire::decode::Decoder;
use crate::wire::encode::Encoder;

/// The numbers a message has on one connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Numbers {
    /// The request it asks or answers.
    pub request_id: Option<u32>,
    /// The view it belongs to.
    pub stream: Option<StreamId>,
}

/// A message this build has read whole, ready to go on.
#[derive(Debug, Clone)]
pub struct Passing {
    frame: Bytes,
    byte: u8,
    numbers: Numbers,
    caller: Option<u32>,
    /// `ERROR` keeps its 1.x fields, so only its request number is shared.
    is_error: bool,
    /// Whether a client sent it. Only then is who speaks and who asked a
    /// hub's to remove.
    is_asked: bool,
}

impl Passing {
    /// Take in what a client sent. Allocates nothing for what is sent per
    /// key.
    ///
    /// # Errors
    ///
    /// [`Unreadable`] when this build can't read it whole, does not know it,
    /// or it is about the client's own connection.
    pub fn from_client(frame: &Bytes) -> Result<Self, Unreadable> {
        match ToServer::decode(frame)? {
            ToServer::Client(message) => Self::new(frame.clone(), message.spec().name, true),
            ToServer::Creator(message) => Err(stays(message.spec().name)),
        }
    }

    /// Take in what another host sent for a client, compressed or not.
    /// Allocates nothing for what is sent per chunk.
    ///
    /// # Errors
    ///
    /// [`Unreadable`], as in [`Self::from_client`].
    pub fn from_server(frame: &Bytes) -> Result<Self, Unreadable> {
        let frame = unpacked(frame)?;
        match FromServer::decode(&frame)? {
            FromServer::Client(message) => Self::new(frame, message.spec().name, false),
            FromServer::Creator(message) => Err(stays(message.spec().name)),
        }
    }

    fn new(frame: Bytes, name: &'static str, is_asked: bool) -> Result<Self, Unreadable> {
        /// What gives a connection an identity is only for that connection.
        const CALLERS: [&str; 5] = [
            "CALLER_ATTACH",
            "CALLER_DETACH",
            "CALLER_ATTACHED",
            "AGENT_REGISTER",
            "AGENT_REGISTERED",
        ];
        let byte = open(&frame).map_err(unread)?.0;
        if is_greeting(byte) || CALLERS.contains(&name) {
            return Err(stays(name));
        }
        let mut passing = Self {
            frame,
            byte,
            numbers: Numbers::default(),
            caller: None,
            is_error: name == "ERROR",
            is_asked,
        };
        passing.read_numbers().map_err(unread)?;
        Ok(passing)
    }

    fn read_numbers(&mut self) -> Result<(), Fault> {
        let mut numbers = Numbers::default();
        let mut caller = None;
        for field in self.fields()? {
            let (id, value, _) = field?;
            let again = match id {
                FIELD_REQUEST => numbers.request_id.replace(number(value)?).is_some(),
                _ if self.is_error => false,
                FIELD_STREAM => numbers.stream.replace(stream(value)?).is_some(),
                FIELD_CALLER => caller.replace(number(value)?).is_some(),
                _ => false,
            };
            // The next host would call it damage and end the connection.
            if again {
                return Err(Fault::damaged("a message", "a number is there twice"));
            }
        }
        self.numbers = numbers;
        self.caller = caller;
        Ok(())
    }

    /// The numbers it came with.
    #[must_use]
    pub const fn numbers(&self) -> Numbers {
        self.numbers
    }

    /// The attached caller it names, on the connection it came from.
    #[must_use]
    pub const fn caller(&self) -> Option<u32> {
        self.caller
    }

    /// Append it to `out` with the numbers it has on the next connection.
    ///
    /// From what a client sent, who speaks is taken off, and so is whatever it
    /// said about who asked: only a hub may say that. `asked_by` is what this one says, and goes
    /// with every request to another host. Allocates nothing without it.
    ///
    /// # Errors
    ///
    /// [`Fault`] when it has a number and `to` does not, or the other way
    /// round. `out` is then as it was.
    pub fn pass(
        &self,
        to: Numbers,
        asked_by: Option<&Attribution>,
        out: &mut BytesMut,
    ) -> Result<(), Fault> {
        let same = |a: bool, b: bool| a == b;
        if !same(self.numbers.request_id.is_some(), to.request_id.is_some())
            || !same(self.numbers.stream.is_some(), to.stream.is_some())
        {
            return Err(Fault::damaged(
                "a message passed on",
                "its numbers differ in kind",
            ));
        }
        let body = open(&self.frame)?.1;
        frame(out, "a message passed on", self.byte, |out| {
            for field in self.fields()? {
                let (id, _, whole) = field?;
                match (id, to) {
                    (
                        FIELD_REQUEST,
                        Numbers {
                            request_id: Some(id),
                            ..
                        },
                    ) => {
                        Encoder::new(out).write_field(FIELD_REQUEST, &id.to_be_bytes());
                    }
                    (
                        FIELD_STREAM,
                        Numbers {
                            stream: Some(id), ..
                        },
                    ) if !self.is_error => {
                        Encoder::new(out).write_field(FIELD_STREAM, &id.get().to_be_bytes());
                    }
                    (FIELD_CALLER | FIELD_ASKED_BY, _) if self.is_asked => {}
                    _ => out.extend_from_slice(&body[whole]),
                }
            }
            if let Some(asked_by) = asked_by {
                Encoder::new(out).write_field(FIELD_ASKED_BY, &json::write(asked_by)?);
            }
            Ok(())
        })
    }

    /// Each field: its id, its value and where all of it is in the body.
    fn fields(&self) -> Result<impl Iterator<Item = Result<Field<'_>, Fault>>, Fault> {
        let mut dec = Decoder::new(open(&self.frame)?.1);
        Ok(std::iter::from_fn(move || {
            let start = dec.position();
            let next = dec.read_field().map_err(|_| Fault::Short("a message"));
            let next = next.transpose()?;
            Some(next.map(|(id, value)| (id, value, start..dec.position())))
        }))
    }
}

type Field<'a> = (u32, &'a [u8], std::ops::Range<usize>);

fn number(value: &[u8]) -> Result<u32, Fault> {
    let value = value.try_into().map(u32::from_be_bytes);
    value.map_err(|_| Fault::damaged("a number", "it is not 4 bytes"))
}

fn stream(value: &[u8]) -> Result<StreamId, Fault> {
    let raw = value.try_into().map_or(0, u64::from_be_bytes);
    StreamId::new(raw).ok_or_else(|| Fault::damaged("a stream", "it is not a number above zero"))
}

const fn unread(fault: Fault) -> Unreadable {
    Unreadable {
        request_id: None,
        byte: None,
        fault,
    }
}

fn stays(name: &'static str) -> Unreadable {
    unread(Fault::unknown("a way to pass on", name))
}

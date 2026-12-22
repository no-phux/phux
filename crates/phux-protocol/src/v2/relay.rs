//! How a hub passes messages on without understanding them.
//!
//! Only the numbers a connection chose for itself change: the request, the
//! stream and the caller. Everything else goes on as it came, fields and
//! values this build does not know included.

use bytes::{Bytes, BytesMut};

use super::client::FromClient;
use super::fault::Fault;
use super::json;
use super::message::{FIELD_CALLER, FIELD_REQUEST, FIELD_STREAM, frame, open};
use super::party::Attribution;
use crate::ids::StreamId;
use crate::wire::decode::Decoder;
use crate::wire::encode::Encoder;

/// The numbers in a message that mean something only on its own connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    /// The message's type byte.
    pub byte: u8,
    /// The request it asks or answers.
    pub request_id: Option<u32>,
    /// The view it belongs to.
    pub stream: Option<StreamId>,
    /// The attached caller it names.
    pub caller: Option<u32>,
}

/// `ERROR`, which keeps its 1.x fields: only its request is a shared one.
const ERROR: u8 = 0xC1;

/// Greeting messages use the shared field ids for other things, and belong to
/// one connection anyway.
const fn is_greeting(byte: u8) -> bool {
    matches!(byte, 0x01 | 0x03 | 0x7F | 0x80 | 0x82 | 0xFF)
}

/// Read a message's numbers and nothing else. Allocates nothing.
///
/// # Errors
///
/// [`Fault`] when `whole` is not one whole frame, or a number is damaged.
pub fn route(whole: &Bytes) -> Result<Route, Fault> {
    let (byte, body) = open(whole)?;
    let mut route = Route {
        byte,
        request_id: None,
        stream: None,
        caller: None,
    };
    if is_greeting(byte) {
        return Ok(route);
    }
    let mut dec = Decoder::new(body);
    while let Some((id, value)) = dec.read_field().map_err(|_| Fault::Short("a frame"))? {
        match id {
            FIELD_REQUEST => route.request_id = Some(number(value)?),
            _ if byte == ERROR => {}
            FIELD_CALLER => route.caller = Some(number(value)?),
            FIELD_STREAM => {
                let raw = value.try_into().map_or(0, u64::from_be_bytes);
                let stream = StreamId::new(raw);
                route.stream = Some(stream.ok_or_else(|| Fault::damaged("a stream", "zero"))?);
            }
            _ => {}
        }
    }
    Ok(route)
}

fn number(value: &[u8]) -> Result<u32, Fault> {
    let value = value.try_into().map(u32::from_be_bytes);
    value.map_err(|_| Fault::damaged("a number", "it is not 4 bytes"))
}

/// Give a message the number its view has on the next connection, in place.
/// For typing and output: it allocates nothing and moves no byte.
///
/// # Errors
///
/// [`Fault`] when the message names no stream.
pub fn retag_stream(whole: &mut [u8], stream: StreamId) -> Result<(), Fault> {
    patch(whole, FIELD_STREAM, &stream.get().to_be_bytes())
}

/// Give an answer the number its request has on the next connection, in
/// place.
///
/// # Errors
///
/// [`Fault`] when the message names no request.
pub fn retag_request(whole: &mut [u8], request_id: u32) -> Result<(), Fault> {
    patch(whole, FIELD_REQUEST, &request_id.to_be_bytes())
}

fn patch(whole: &mut [u8], field: u32, with: &[u8]) -> Result<(), Fault> {
    /// The length prefix and the type byte.
    const HEAD: usize = 5;
    let missing = || Fault::damaged("a frame", "it has no number to change");
    let mut dec = Decoder::new(whole.get(HEAD..).ok_or_else(missing)?);
    let end = loop {
        let next = dec.read_field().map_err(|_| Fault::Short("a frame"))?;
        let (id, value) = next.ok_or_else(missing)?;
        if id == field && value.len() == with.len() {
            break HEAD + dec.position();
        }
    };
    let slot = whole.get_mut(end - with.len()..end).ok_or_else(missing)?;
    slot.copy_from_slice(with);
    Ok(())
}

/// Copy a client's request for the next host, under that link's number.
///
/// The caller's number goes, because it means nothing there, and
/// `asked_by` takes its place where the message has room for it. Whatever the
/// client itself put in that field goes too.
///
/// # Errors
///
/// [`Fault`] when `whole` is not a frame, or `asked_by` can't be written.
pub fn onward(
    whole: &Bytes,
    request_id: u32,
    asked_by: &Attribution,
    out: &mut BytesMut,
) -> Result<(), Fault> {
    let (byte, body) = open(whole)?;
    let spec = FromClient::SPECS.iter().find(|spec| spec.byte == byte);
    let asker = spec.and_then(|spec| spec.fields.iter().find(|field| field.name == "asked_by"));
    let asker = asker.map(|field| field.id);
    frame(out, "a relayed request", byte, |out| {
        let mut to = Encoder::new(out);
        to.write_field(FIELD_REQUEST, &request_id.to_be_bytes());
        let mut dec = Decoder::new(body);
        while let Some((id, value)) = dec.read_field().map_err(|_| Fault::Short("a frame"))? {
            if id != FIELD_REQUEST && id != FIELD_CALLER && Some(id) != asker {
                to.write_field(id, value);
            }
        }
        if let Some(asker) = asker {
            to.write_field(asker, &json::write(asked_by)?);
        }
        Ok(())
    })
}

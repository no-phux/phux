//! The `FORWARD_*` command bodies, their replies, and the forward events:
//! positional, byte-bounded records (`crate::forward`).

use crate::forward::{
    ForwardChunk, ForwardDirection, ForwardListener, ForwardOp, ForwardSpec, ForwardTraffic,
    MAX_FORWARD_CHUNK_BYTES, MAX_FORWARD_LISTENERS, op_fits,
};
use crate::wire::decode::Decoder;
use crate::wire::encode::Encoder;
use crate::wire::error::DecodeError;
use crate::wire::frame::command_codec::unknown_command;
use crate::wire::frame::{
    COMMAND_TAG_AGENT_OFFER, COMMAND_TAG_AGENT_REPLY, COMMAND_TAG_FORWARD_ANNOUNCE,
    COMMAND_TAG_FORWARD_CLOSE, COMMAND_TAG_FORWARD_LIST, COMMAND_TAG_FORWARD_LISTEN,
    COMMAND_TAG_FORWARD_OPEN, COMMAND_TAG_FORWARD_READ, COMMAND_TAG_FORWARD_STOP,
    COMMAND_TAG_FORWARD_WRITE, COMMAND_VALUE_TAG_FORWARD_CHUNK, COMMAND_VALUE_TAG_FORWARD_LISTENER,
    COMMAND_VALUE_TAG_FORWARD_LISTENERS,
};

pub(super) fn encode_op(op: &ForwardOp, enc: &mut Encoder<'_>) {
    match op {
        ForwardOp::Open { addr, port } => {
            enc.write_u8(COMMAND_TAG_FORWARD_OPEN);
            enc.write_str(addr);
            enc.write_u16_be(*port);
        }
        ForwardOp::OpenUnix { path } => {
            enc.write_u8(crate::wire::frame::COMMAND_TAG_FORWARD_OPEN_UNIX);
            enc.write_str(path);
        }
        ForwardOp::Read { id, max_bytes } => {
            enc.write_u8(COMMAND_TAG_FORWARD_READ);
            enc.write_u64_be(*id);
            enc.write_u32_be(*max_bytes);
        }
        ForwardOp::Write { id, bytes, fin } => {
            enc.write_u8(COMMAND_TAG_FORWARD_WRITE);
            enc.write_u64_be(*id);
            enc.write_bytes(bytes);
            enc.write_u8(u8::from(*fin));
        }
        ForwardOp::Close { id } => {
            enc.write_u8(COMMAND_TAG_FORWARD_CLOSE);
            enc.write_u64_be(*id);
        }
        ForwardOp::Listen { spec } => {
            enc.write_u8(COMMAND_TAG_FORWARD_LISTEN);
            encode_spec(spec, enc);
        }
        ForwardOp::Announce { spec } => {
            enc.write_u8(COMMAND_TAG_FORWARD_ANNOUNCE);
            encode_spec(spec, enc);
        }
        ForwardOp::List => enc.write_u8(COMMAND_TAG_FORWARD_LIST),
        ForwardOp::Stop { listener } => {
            enc.write_u8(COMMAND_TAG_FORWARD_STOP);
            enc.write_u64_be(*listener);
        }
        ForwardOp::AgentOffer => enc.write_u8(COMMAND_TAG_AGENT_OFFER),
        ForwardOp::AgentReply { id, message } => {
            enc.write_u8(COMMAND_TAG_AGENT_REPLY);
            enc.write_u64_be(*id);
            enc.write_bytes(message);
        }
    }
}

/// Decode a `FORWARD_*` command; any other tag is an unknown command.
pub(super) fn decode_op(tag: u8, dec: &mut Decoder<'_>) -> Result<ForwardOp, DecodeError> {
    let op = match tag {
        COMMAND_TAG_FORWARD_OPEN => ForwardOp::Open {
            addr: dec.read_str()?.to_owned(),
            port: dec.read_u16_be()?,
        },
        crate::wire::frame::COMMAND_TAG_FORWARD_OPEN_UNIX => ForwardOp::OpenUnix {
            path: dec.read_str()?.to_owned(),
        },
        COMMAND_TAG_FORWARD_READ => ForwardOp::Read {
            id: dec.read_u64_be()?,
            max_bytes: dec.read_u32_be()?,
        },
        COMMAND_TAG_FORWARD_WRITE => ForwardOp::Write {
            id: dec.read_u64_be()?,
            bytes: read_chunk_bytes(dec)?,
            fin: dec.read_bool("ForwardWrite.fin")?,
        },
        COMMAND_TAG_FORWARD_CLOSE => ForwardOp::Close {
            id: dec.read_u64_be()?,
        },
        COMMAND_TAG_FORWARD_LISTEN => ForwardOp::Listen {
            spec: decode_spec(dec)?,
        },
        COMMAND_TAG_FORWARD_ANNOUNCE => ForwardOp::Announce {
            spec: decode_spec(dec)?,
        },
        COMMAND_TAG_FORWARD_LIST => ForwardOp::List,
        COMMAND_TAG_FORWARD_STOP => ForwardOp::Stop {
            listener: dec.read_u64_be()?,
        },
        COMMAND_TAG_AGENT_OFFER => ForwardOp::AgentOffer,
        COMMAND_TAG_AGENT_REPLY => ForwardOp::AgentReply {
            id: dec.read_u64_be()?,
            message: read_chunk_bytes(dec)?,
        },
        _ => return Err(unknown_command(tag)),
    };
    if op_fits(&op) {
        Ok(op)
    } else {
        Err(DecodeError::ForwardLimitExceeded)
    }
}

pub(super) fn encode_chunk(chunk: &ForwardChunk, enc: &mut Encoder<'_>) {
    enc.write_u8(COMMAND_VALUE_TAG_FORWARD_CHUNK);
    enc.write_bytes(&chunk.bytes);
    enc.write_u8(u8::from(chunk.eof));
}

pub(super) fn decode_chunk(dec: &mut Decoder<'_>) -> Result<ForwardChunk, DecodeError> {
    Ok(ForwardChunk {
        bytes: read_chunk_bytes(dec)?,
        eof: dec.read_bool("ForwardChunk.eof")?,
    })
}

fn encode_spec(spec: &ForwardSpec, enc: &mut Encoder<'_>) {
    enc.write_str(&spec.listen_host);
    enc.write_u16_be(spec.listen_port);
    enc.write_str(&spec.host);
    enc.write_u16_be(spec.port);
}

/// A [`ForwardSpec`]; the caller checks its bounds.
fn decode_spec(dec: &mut Decoder<'_>) -> Result<ForwardSpec, DecodeError> {
    Ok(ForwardSpec {
        listen_host: dec.read_str()?.to_owned(),
        listen_port: dec.read_u16_be()?,
        host: dec.read_str()?.to_owned(),
        port: dec.read_u16_be()?,
    })
}

/// A `FORWARD_LISTEN` or `FORWARD_ANNOUNCE` reply.
pub(super) fn encode_listener_value(listener: &ForwardListener, enc: &mut Encoder<'_>) {
    enc.write_u8(COMMAND_VALUE_TAG_FORWARD_LISTENER);
    encode_listener(listener, enc);
}

/// A `FORWARD_LIST` reply: a `u16` count, then each listener.
pub(super) fn encode_listeners_value(listeners: &[ForwardListener], enc: &mut Encoder<'_>) {
    enc.write_u8(COMMAND_VALUE_TAG_FORWARD_LISTENERS);
    // Over the bound the decoder refuses the reply, as for any oversized field.
    enc.write_u16_be(u16::try_from(listeners.len()).unwrap_or(u16::MAX));
    for listener in listeners {
        encode_listener(listener, enc);
    }
}

fn encode_listener(listener: &ForwardListener, enc: &mut Encoder<'_>) {
    enc.write_u64_be(listener.id);
    enc.write_u8(listener.direction.to_u8());
    enc.write_u64_be(listener.client_id);
    enc.write_str(&listener.client_name);
    encode_spec(&listener.spec, enc);
    enc.write_u64_be(listener.since_ms);
    enc.write_option(listener.traffic, |enc, traffic| {
        enc.write_u32_be(traffic.active);
        enc.write_u64_be(traffic.to_target);
        enc.write_u64_be(traffic.from_target);
    });
}

pub(super) fn decode_listener(dec: &mut Decoder<'_>) -> Result<ForwardListener, DecodeError> {
    let id = dec.read_u64_be()?;
    let direction = dec.read_u8()?;
    let direction = ForwardDirection::from_u8(direction)
        .ok_or_else(|| DecodeError::unknown_enum("ForwardListener.direction", direction))?;
    let listener = ForwardListener {
        id,
        direction,
        client_id: dec.read_u64_be()?,
        client_name: dec.read_str()?.to_owned(),
        spec: decode_spec(dec)?,
        since_ms: dec.read_u64_be()?,
        traffic: dec.read_option("ForwardListener.traffic", |dec| {
            Ok(ForwardTraffic {
                active: dec.read_u32_be()?,
                to_target: dec.read_u64_be()?,
                from_target: dec.read_u64_be()?,
            })
        })?,
    };
    if listener.fits() {
        Ok(listener)
    } else {
        Err(DecodeError::ForwardLimitExceeded)
    }
}

/// Refused before anything is allocated when the count is over the bound.
pub(super) fn decode_listeners(dec: &mut Decoder<'_>) -> Result<Vec<ForwardListener>, DecodeError> {
    let count = usize::from(dec.read_u16_be()?);
    if count > MAX_FORWARD_LISTENERS {
        return Err(DecodeError::ForwardLimitExceeded);
    }
    (0..count).map(|_| decode_listener(dec)).collect()
}

/// An `agent_request` event body: the request's id, then the ssh-agent
/// message.
pub(super) fn encode_agent_request(id: u64, message: &[u8], enc: &mut Encoder<'_>) {
    enc.write_u64_be(id);
    enc.write_bytes(message);
}

pub(super) fn decode_agent_request(dec: &mut Decoder<'_>) -> Result<(u64, Vec<u8>), DecodeError> {
    Ok((dec.read_u64_be()?, read_chunk_bytes(dec)?))
}

/// A chunk or an ssh-agent message (the two bounds are equal), refused
/// before it is copied when over the bound.
fn read_chunk_bytes(dec: &mut Decoder<'_>) -> Result<Vec<u8>, DecodeError> {
    let bytes = dec.read_bytes()?;
    if bytes.len() > MAX_FORWARD_CHUNK_BYTES {
        return Err(DecodeError::ForwardLimitExceeded);
    }
    Ok(bytes.to_vec())
}

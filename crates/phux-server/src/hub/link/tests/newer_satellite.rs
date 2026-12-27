//! A newer 1.x satellite's unknown-value frame is skipped, not fatal: the link survives, and a request it answered settles `UNREADABLE_REPLY`.

use bytes::BytesMut;
use phux_protocol::caps::BootstrapLimits;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::encode::Encoder;
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, ErrorCode, StateScope, TYPE_COMMAND_RESULT,
    TYPE_DIRECTORY_LISTING, TYPE_RESOURCE_CLOSED,
};

use super::*;

/// A framed message of `type_byte` with these TLV fields, in order.
fn framed(type_byte: u8, fields: &[(u32, &[u8])]) -> Vec<u8> {
    let mut body = BytesMut::new();
    let mut enc = Encoder::new(&mut body);
    enc.write_u8(type_byte);
    for (id, value) in fields {
        enc.write_field(*id, value);
    }
    let mut out = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
    out.extend_from_slice(&body);
    out
}

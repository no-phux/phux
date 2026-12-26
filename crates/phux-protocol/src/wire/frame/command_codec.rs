//! Control-plane command, command-result, and agent-event codecs.

use bytes::BytesMut;

use crate::ids::{ClientId, FileUploadId, GroupId, IdempotencyKey, InputOperationId, ResourceKind};
use crate::input::InputEvent;
use crate::wire::decode::{Decoder, u8_value, u64_value, utf8_value};
use crate::wire::encode::Encoder;
use crate::wire::error::DecodeError;
use crate::wire::field;
use crate::wire::info::{
    decode_client_id, decode_session_snapshot, encode_client_id, encode_session_snapshot,
};

use super::codec::encode_optional_u32;
// Every tag and body type the child codecs name.
use super::*;

mod clipboard;
mod command_bodies;
mod command_decode;
mod command_encode;
mod event_decode;
mod event_encode;
mod forward;
mod json_decode;
mod mirror;
mod open_url;
mod result;
mod undo_close;

use command_bodies::{
    checkout_decode_error, decode_acquire_input_command, decode_checkout_command,
    decode_detach_clients_command, decode_file_upload_id, decode_get_file_command,
    decode_get_terminal_state_command, decode_optional_client_id, decode_optional_sha256,
    decode_put_file_command, decode_report_agent_state_command, decode_report_asked_command,
    decode_resource_ids, decode_signal_terminal_command, decode_state_scope,
    decode_subscribe_terminal_events_command,
};
use command_decode::decode_optional_key;
pub(in crate::wire) use command_decode::{decode_command, unknown_command};
pub(in crate::wire) use command_encode::encode_command;
use command_encode::encode_optional_client_id;
pub(in crate::wire) use event_decode::decode_agent_event;
use event_decode::decode_asked_event;
pub(in crate::wire) use event_encode::encode_agent_event;
use event_encode::{decode_approval_event, encode_asked_fields};
#[cfg(feature = "line2")]
pub(crate) use result::write_file_chunk;
pub(in crate::wire) use result::{
    decode_command_result, decode_optional_i32, encode_command_result, encode_optional_i32,
};

// `Command` and `CommandResult`: a tag, then a positional body.

// `AgentEvent`: `tag: u8` + a length-prefixed body, so an
// unknown tag is captured verbatim as `Unknown` and a known body is bounded
// by its own length.

/// Write one input event by itself, as protocol 2 carries it
/// ([`crate::v2::terminal`]).
#[cfg(feature = "line2")]
pub(crate) fn write_input_event(event: &InputEvent, out: &mut BytesMut) {
    command_encode::encode_input_event_body(event, &mut Encoder::new(out));
}

/// Read what [`write_input_event`] wrote, and nothing after it.
#[cfg(feature = "line2")]
pub(crate) fn read_input_event(bytes: &[u8]) -> Option<InputEvent> {
    let mut from = Decoder::new(bytes);
    let event = command_decode::decode_input_event_body(&mut from).ok()?;
    from.remaining().is_empty().then_some(event)
}

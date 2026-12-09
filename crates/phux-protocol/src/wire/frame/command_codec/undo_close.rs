//! The `HOLD_CLOSE` and `REOPEN_CLOSED` bodies (Undo Close).

use crate::wire::decode::Decoder;
use crate::wire::encode::Encoder;
use crate::wire::error::DecodeError;
use crate::wire::frame::command_codec::unknown_command;
use crate::wire::frame::{COMMAND_TAG_HOLD_CLOSE, COMMAND_TAG_REOPEN_CLOSED, Command};

pub(super) fn encode(command: &Command, enc: &mut Encoder<'_>) {
    match command {
        Command::HoldClose {
            ids,
            grace_ms,
            end_session,
        } => {
            enc.write_u8(COMMAND_TAG_HOLD_CLOSE);
            super::command_encode::encode_resource_ids(ids, enc);
            enc.write_u32_be(*grace_ms);
            enc.write_u8(u8::from(*end_session));
        }
        Command::ReopenClosed { ids } => {
            enc.write_u8(COMMAND_TAG_REOPEN_CLOSED);
            super::command_encode::encode_resource_ids(ids, enc);
        }
        _ => unreachable!("only Undo Close commands are encoded here"),
    }
}

pub(super) fn decode(tag: u8, dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    let ids = super::decode_resource_ids(dec)?;
    match tag {
        COMMAND_TAG_HOLD_CLOSE => Ok(Command::HoldClose {
            ids,
            grace_ms: dec.read_u32_be()?,
            end_session: dec.read_bool("HoldClose.end_session")?,
        }),
        COMMAND_TAG_REOPEN_CLOSED => Ok(Command::ReopenClosed { ids }),
        _ => Err(unknown_command(tag)),
    }
}

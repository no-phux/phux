//! The `CLIPBOARD_COPY`, `CLIPBOARD_PASTE` and `CLIPBOARD_REFUSE` bodies
//! (`crate::clipboard`).

use crate::clipboard::{ClipboardOp, ClipboardRefusal};
use crate::ids::ResourceId;
use crate::wire::decode::Decoder;
use crate::wire::encode::Encoder;
use crate::wire::error::DecodeError;
use crate::wire::frame::command_codec::unknown_command;
use crate::wire::frame::{
    COMMAND_TAG_CLIPBOARD_COPY, COMMAND_TAG_CLIPBOARD_PASTE, COMMAND_TAG_CLIPBOARD_REFUSE, Command,
};

pub(super) fn encode(terminal_id: &ResourceId, op: &ClipboardOp, enc: &mut Encoder<'_>) {
    enc.write_u8(match op {
        ClipboardOp::Copy { .. } => COMMAND_TAG_CLIPBOARD_COPY,
        ClipboardOp::Paste => COMMAND_TAG_CLIPBOARD_PASTE,
        ClipboardOp::Refuse { .. } => COMMAND_TAG_CLIPBOARD_REFUSE,
    });
    super::encode_terminal_id(terminal_id, enc);
    match op {
        ClipboardOp::Copy { text } => enc.write_str(text),
        ClipboardOp::Paste => {}
        ClipboardOp::Refuse { reason } => enc.write_u8(reason.to_u8()),
    }
}

pub(super) fn decode(tag: u8, dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    let terminal_id = super::decode_terminal_id(dec)?;
    let op = match tag {
        COMMAND_TAG_CLIPBOARD_COPY => ClipboardOp::Copy {
            text: dec.read_str()?.to_owned(),
        },
        COMMAND_TAG_CLIPBOARD_PASTE => ClipboardOp::Paste,
        COMMAND_TAG_CLIPBOARD_REFUSE => ClipboardOp::Refuse {
            reason: ClipboardRefusal::from_u8(dec.read_u8()?),
        },
        _ => return Err(unknown_command(tag)),
    };
    Ok(Command::Clipboard { terminal_id, op })
}

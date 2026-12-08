//! The `CLIPBOARD_COPY`, `CLIPBOARD_PASTE` and `CLIPBOARD_REFUSE` bodies
//! and the `clipboard` event's (`crate::clipboard`).

use crate::clipboard::{ClipboardOp, ClipboardRefusal};
use crate::ids::ResourceId;
use crate::wire::decode::Decoder;
use crate::wire::encode::Encoder;
use crate::wire::error::DecodeError;
use crate::wire::frame::command_codec::unknown_command;
use crate::wire::frame::{
    AgentEvent, COMMAND_TAG_CLIPBOARD_COPY, COMMAND_TAG_CLIPBOARD_PASTE,
    COMMAND_TAG_CLIPBOARD_REFUSE, Command, EVENT_TAG_CLIPBOARD,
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

/// A `clipboard` event body; `None` for another tag or a malformed body.
pub(super) fn decode_event(tag: u8, body: &[u8]) -> Option<AgentEvent> {
    if tag != EVENT_TAG_CLIPBOARD {
        return None;
    }
    let text = Decoder::new(body)
        .read_option("Clipboard.text", |dec| dec.read_str().map(str::to_owned))
        .ok()?;
    Some(AgentEvent::Clipboard { text })
}

//! Decoding a `Command` by its tag, one family of tags per function.

use super::{
    COMMAND_TAG_ACQUIRE_INPUT, COMMAND_TAG_APPLY_INPUT, COMMAND_TAG_ATTACH_RESOURCE,
    COMMAND_TAG_CLOSE_TAB_RESOURCES, COMMAND_TAG_DETACH_RESOURCE, COMMAND_TAG_GET_SCREEN,
    COMMAND_TAG_GET_STATE, COMMAND_TAG_GET_TERMINAL_STATE, COMMAND_TAG_KILL_RESOURCE,
    COMMAND_TAG_KILL_RESOURCES, COMMAND_TAG_PUBLISH_RESOURCE_STATE, COMMAND_TAG_PUT_FILE,
    COMMAND_TAG_RELEASE_INPUT, COMMAND_TAG_REPORT_ASKED, COMMAND_TAG_ROUTE_INPUT,
    COMMAND_TAG_SIGNAL_TERMINAL, COMMAND_TAG_UPGRADE, Command, DecodeError, Decoder,
    INPUT_EVENT_TAG_FOCUS, INPUT_EVENT_TAG_KEY, INPUT_EVENT_TAG_MOUSE, INPUT_EVENT_TAG_PASTE,
    IdempotencyKey, InputEvent, InputOperationId, MAX_APPLY_INPUT_COMMAND_BODY,
    MAX_APPLY_INPUT_EVENTS, decode_acquire_input_command, decode_checkout_command,
    decode_focus_event, decode_get_terminal_state_command, decode_key_event, decode_mouse_event,
    decode_optional_u32, decode_paste_event, decode_put_file_command, decode_report_asked_command,
    decode_resource_ids, decode_signal_terminal_command, decode_state_scope, decode_terminal_id,
};
use crate::wire::frame::{
    COMMAND_TAG_AGENT_OFFER, COMMAND_TAG_AGENT_REPLY, COMMAND_TAG_ARRANGEMENT_LOCK,
    COMMAND_TAG_ARRANGEMENT_REPLACE, COMMAND_TAG_CHECKOUT, COMMAND_TAG_CLIPBOARD_COPY,
    COMMAND_TAG_CLIPBOARD_PASTE, COMMAND_TAG_CLIPBOARD_REFUSE, COMMAND_TAG_CREDENTIALS,
    COMMAND_TAG_FORWARD_CLOSE, COMMAND_TAG_FORWARD_OPEN, COMMAND_TAG_FORWARD_READ,
    COMMAND_TAG_FORWARD_WRITE, COMMAND_TAG_GET_ORGANIZATION, COMMAND_TAG_HOST_CHECKLIST,
    COMMAND_TAG_MIRROR, COMMAND_TAG_NATIVE_AGENT, COMMAND_TAG_OPEN_URL, COMMAND_TAG_OPEN_URL_REPLY,
    COMMAND_TAG_SEND_DOCUMENT_INPUT, COMMAND_TAG_SESSION_KILL,
};
use crate::wire::info::decode_counted;

pub(super) fn decode_input_event(dec: &mut Decoder<'_>) -> Result<InputEvent, DecodeError> {
    dec.read_record(decode_input_event_body)
}

pub(super) fn decode_input_event_body(dec: &mut Decoder<'_>) -> Result<InputEvent, DecodeError> {
    let tag = dec.read_u8()?;
    match tag {
        INPUT_EVENT_TAG_KEY => Ok(InputEvent::Key(decode_key_event(dec)?)),
        INPUT_EVENT_TAG_MOUSE => Ok(InputEvent::Mouse(decode_mouse_event(dec)?)),
        INPUT_EVENT_TAG_FOCUS => Ok(InputEvent::Focus(decode_focus_event(dec.read_u8()?)?)),
        INPUT_EVENT_TAG_PASTE => Ok(InputEvent::Paste(decode_paste_event(dec)?)),
        other => Err(DecodeError::unknown_enum("InputEvent", other)),
    }
}

/// Decode a `Command`: one flat dispatch from the tag byte to the decoder
/// of the family that owns it. A tag no family owns, including a reserved or
/// freed one, is `UnknownEnumValue { field: "Command" }`.
pub(in crate::wire) fn decode_command(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    // Measured before the tag byte: `APPLY_INPUT`'s cap is on the whole
    // command body.
    let command_body_len = dec.remaining_in_body();
    let tag = dec.read_u8()?;
    match tag {
        COMMAND_TAG_HOST_CHECKLIST => Ok(Command::HostChecklist),
        COMMAND_TAG_CREDENTIALS => super::json_decode::decode_credentials_command(dec),
        COMMAND_TAG_NATIVE_AGENT => super::json_decode::decode_native_agent_command(dec),
        COMMAND_TAG_ATTACH_RESOURCE | COMMAND_TAG_DETACH_RESOURCE | COMMAND_TAG_KILL_RESOURCE => {
            decode_terminal_subscription_command(tag, dec)
        }
        COMMAND_TAG_GET_SCREEN
        | COMMAND_TAG_ROUTE_INPUT
        | COMMAND_TAG_APPLY_INPUT
        | COMMAND_TAG_GET_TERMINAL_STATE
        | COMMAND_TAG_PUT_FILE
        | COMMAND_TAG_CHECKOUT => decode_live_affordance_command(tag, dec, command_body_len),
        COMMAND_TAG_ACQUIRE_INPUT | COMMAND_TAG_RELEASE_INPUT | COMMAND_TAG_SIGNAL_TERMINAL => {
            decode_supervisory_command(tag, dec)
        }
        COMMAND_TAG_REPORT_ASKED => decode_report_asked_command(dec),
        COMMAND_TAG_GET_STATE
        | COMMAND_TAG_KILL_RESOURCES
        | COMMAND_TAG_CLOSE_TAB_RESOURCES
        | COMMAND_TAG_UPGRADE => decode_session_command(tag, dec),
        COMMAND_TAG_PUBLISH_RESOURCE_STATE | COMMAND_TAG_SEND_DOCUMENT_INPUT => {
            decode_resource_command(tag, dec)
        }
        // The whole organization range, freed `0x2a` included: its
        // field-tagged body is read before the tag is matched, so a freed tag
        // with a malformed body fails as malformed.
        COMMAND_TAG_GET_ORGANIZATION..=COMMAND_TAG_ARRANGEMENT_REPLACE
        | crate::wire::frame::COMMAND_TAG_SESSION_ENSURE
        | crate::wire::frame::COMMAND_TAG_PROCESS_STOP
        | COMMAND_TAG_SESSION_KILL
        | COMMAND_TAG_ARRANGEMENT_LOCK => crate::wire::frame::org::decode_org_command(tag, dec),
        COMMAND_TAG_MIRROR => super::mirror::decode_command(dec),
        COMMAND_TAG_FORWARD_OPEN
        | COMMAND_TAG_FORWARD_READ
        | COMMAND_TAG_FORWARD_WRITE
        | COMMAND_TAG_FORWARD_CLOSE
        | COMMAND_TAG_AGENT_OFFER
        | COMMAND_TAG_AGENT_REPLY
        | crate::wire::frame::COMMAND_TAG_FORWARD_LISTEN
        | crate::wire::frame::COMMAND_TAG_FORWARD_ANNOUNCE
        | crate::wire::frame::COMMAND_TAG_FORWARD_LIST
        | crate::wire::frame::COMMAND_TAG_FORWARD_STOP
        | crate::wire::frame::COMMAND_TAG_FORWARD_OPEN_UNIX => {
            super::forward::decode_op(tag, dec).map(|op| Command::Forward { op })
        }
        COMMAND_TAG_OPEN_URL | COMMAND_TAG_OPEN_URL_REPLY => super::open_url::decode(tag, dec),
        COMMAND_TAG_CLIPBOARD_COPY | COMMAND_TAG_CLIPBOARD_PASTE | COMMAND_TAG_CLIPBOARD_REFUSE => {
            super::clipboard::decode(tag, dec)
        }
        crate::wire::frame::COMMAND_TAG_HOLD_CLOSE
        | crate::wire::frame::COMMAND_TAG_REOPEN_CLOSED => super::undo_close::decode(tag, dec),
        crate::wire::frame::COMMAND_TAG_SEARCH => {
            let panes = super::decode_resource_ids(dec)?;
            crate::search::SearchQuery::decode(panes, dec).map(|query| Command::Search { query })
        }
        crate::wire::frame::COMMAND_TAG_SHARE => super::json_decode::decode_share_command(dec),
        crate::wire::frame::COMMAND_TAG_AGENT_SESSION_ENDPOINT => {
            Ok(Command::AgentSessionEndpoint {
                agent_session_id: decode_terminal_id(dec)?,
            })
        }
        _ => Err(unknown_command(tag)),
    }
}

/// A command tag no decoder owns.
pub(in crate::wire) fn unknown_command(tag: u8) -> DecodeError {
    DecodeError::unknown_enum("Command", tag)
}

/// Decode the producer's `PUBLISH_RESOURCE_STATE` and the viewer's `SEND_DOCUMENT_INPUT`.
pub(super) fn decode_resource_command(
    tag: u8,
    dec: &mut Decoder<'_>,
) -> Result<Command, DecodeError> {
    let command = match tag {
        COMMAND_TAG_PUBLISH_RESOURCE_STATE => decode_publish_resource_state_command(dec)?,
        crate::wire::frame::COMMAND_TAG_SEND_DOCUMENT_INPUT => Command::SendDocumentInput {
            terminal_id: decode_terminal_id(dec)?,
            // A record, so a newer intent's trailing bytes are skipped and
            // the optional fields after it stay in place.
            intent: dec.read_record(|dec| crate::wire::frame::DocumentInput::decode(dec))?,
            // Trailing and optional: an older sender writes no byte.
            control: if dec.at_body_end() {
                None
            } else {
                match dec.read_u8()? {
                    crate::wire::frame::CONTROL_UNRESTRICTED => None,
                    bits => Some(crate::wire::frame::ControlClasses::from_bits(bits)),
                }
            },
            on_behalf_of: if dec.at_body_end() {
                None
            } else {
                Some(crate::wire::frame::OnBehalfOf::decode(dec)?)
            },
        },
        _ => return Err(unknown_command(tag)),
    };
    Ok(command)
}

/// Decode `PUBLISH_RESOURCE_STATE`, refusing an empty or over-
/// [`MAX_PUBLISH_BYTES`] payload before copying it.
pub(super) fn decode_publish_resource_state_command(
    dec: &mut Decoder<'_>,
) -> Result<Command, DecodeError> {
    let terminal_id = decode_terminal_id(dec)?;
    let bytes = dec.read_bytes()?;
    if bytes.is_empty() || bytes.len() > crate::wire::frame::MAX_PUBLISH_BYTES {
        return Err(DecodeError::AppendResourceOutputLimitExceeded);
    }
    Ok(Command::PublishResourceState {
        terminal_id,
        bytes: bytes.to_vec(),
    })
}

/// Decode `ATTACH_RESOURCE`, `DETACH_RESOURCE`, and `KILL_RESOURCE`.
pub(super) fn decode_terminal_subscription_command(
    tag: u8,
    dec: &mut Decoder<'_>,
) -> Result<Command, DecodeError> {
    let command = match tag {
        COMMAND_TAG_ATTACH_RESOURCE => Command::AttachResource {
            terminal_id: decode_terminal_id(dec)?,
            // Role (ADR-0127) and agent resume cursor, each behind a
            // presence byte; absent role = default.
            role_policy: dec.read_option("Option<RolePolicy> tag", |d| {
                crate::wire::frame::RolePolicy::from_wire(d.read_u8()?)
            })?,
            agent_after_seq: dec.read_option("Option<u64> tag", Decoder::read_u64_be)?,
            // Trailing and optional: an older sender writes no byte.
            size: if dec.at_body_end() {
                None
            } else {
                // A zero axis is no size, so a later field can follow one.
                let (cols, rows) = (dec.read_u16_be()?, dec.read_u16_be()?);
                let cell_px = (dec.read_u16_be()?, dec.read_u16_be()?);
                (cols != 0 && rows != 0).then_some(crate::wire::frame::AttachSize {
                    cols,
                    rows,
                    cell_px: (cell_px != (0, 0)).then_some(cell_px),
                })
            },
        },
        COMMAND_TAG_DETACH_RESOURCE => Command::DetachResource {
            terminal_id: decode_terminal_id(dec)?,
        },
        COMMAND_TAG_KILL_RESOURCE => Command::KillResource {
            terminal_id: decode_terminal_id(dec)?,
            operation_id: decode_optional_key(dec)?,
        },
        _ => return Err(unknown_command(tag)),
    };
    Ok(command)
}

/// Read the presence-tagged `operation_id`; a present key must be 16
/// non-zero bytes.
pub(super) fn decode_optional_key(
    dec: &mut Decoder<'_>,
) -> Result<Option<IdempotencyKey>, DecodeError> {
    dec.read_option("Option<IdempotencyKey> tag", |dec| {
        let bytes: [u8; 16] = dec.read_array()?;
        IdempotencyKey::new(bytes).ok_or(DecodeError::InvalidIdempotencyKey)
    })
}

/// Decode the agent affordances. `command_body_len`, measured before
/// the tag byte, bounds `APPLY_INPUT`.
pub(super) fn decode_live_affordance_command(
    tag: u8,
    dec: &mut Decoder<'_>,
    command_body_len: usize,
) -> Result<Command, DecodeError> {
    let command = match tag {
        COMMAND_TAG_GET_SCREEN => decode_get_screen_command(dec)?,
        COMMAND_TAG_ROUTE_INPUT => Command::RouteInput {
            terminal_id: decode_terminal_id(dec)?,
            event: decode_input_event(dec)?,
        },
        COMMAND_TAG_APPLY_INPUT => decode_apply_input_command(dec, command_body_len)?,
        COMMAND_TAG_GET_TERMINAL_STATE => decode_get_terminal_state_command(dec)?,
        COMMAND_TAG_PUT_FILE => decode_put_file_command(dec)?,
        crate::wire::frame::COMMAND_TAG_CHECKOUT => decode_checkout_command(dec)?,
        _ => return Err(unknown_command(tag)),
    };
    Ok(command)
}

/// Decode the ADR-0033 supervisory verbs.
pub(super) fn decode_supervisory_command(
    tag: u8,
    dec: &mut Decoder<'_>,
) -> Result<Command, DecodeError> {
    let command = match tag {
        COMMAND_TAG_ACQUIRE_INPUT => decode_acquire_input_command(dec)?,
        COMMAND_TAG_RELEASE_INPUT => Command::ReleaseInput {
            terminal_id: decode_terminal_id(dec)?,
        },
        COMMAND_TAG_SIGNAL_TERMINAL => decode_signal_terminal_command(dec)?,
        _ => return Err(unknown_command(tag)),
    };
    Ok(command)
}

/// Decode the session- and server-scoped commands.
pub(super) fn decode_session_command(
    tag: u8,
    dec: &mut Decoder<'_>,
) -> Result<Command, DecodeError> {
    let command = match tag {
        COMMAND_TAG_GET_STATE => Command::GetState {
            scope: decode_state_scope(dec)?,
        },
        COMMAND_TAG_KILL_RESOURCES => Command::KillResources {
            ids: decode_resource_ids(dec)?,
            operation_id: decode_optional_key(dec)?,
        },
        COMMAND_TAG_CLOSE_TAB_RESOURCES => Command::CloseTabResources {
            ids: decode_resource_ids(dec)?,
        },
        COMMAND_TAG_UPGRADE => Command::Upgrade,
        _ => return Err(unknown_command(tag)),
    };
    Ok(command)
}

/// The highest `GET_SCREEN` format selector this build renders.
const MAX_GET_SCREEN_FORMAT: u8 = 2;

pub(super) fn decode_get_screen_command(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    let terminal_id = decode_terminal_id(dec)?;
    let request_scrollback = decode_optional_u32(dec)?;
    let cells = dec.read_bool("GetScreen.cells")?;
    let format = dec.read_u8()?;
    // `0` none, `1` HTML, `2` VT; a newer selector is refused as unsupported.
    if format & crate::wire::frame::GET_SCREEN_FORMAT_SELECTOR_MASK > MAX_GET_SCREEN_FORMAT {
        return Err(DecodeError::unknown_enum("GetScreen.format", format));
    }
    Ok(Command::GetScreen {
        terminal_id,
        request_scrollback,
        cells,
        format,
    })
}

/// Decode `APPLY_INPUT`, bounded on the body length and the event count.
pub(super) fn decode_apply_input_command(
    dec: &mut Decoder<'_>,
    command_body_len: usize,
) -> Result<Command, DecodeError> {
    if command_body_len > MAX_APPLY_INPUT_COMMAND_BODY {
        return Err(DecodeError::ApplyInputLimitExceeded);
    }
    let bytes: [u8; 16] = dec.read_array()?;
    let operation_id = InputOperationId::new(bytes).ok_or(DecodeError::InvalidInputOperationId)?;
    let terminal_id = decode_terminal_id(dec)?;
    let count = usize::from(dec.read_u16_be()?);
    if count > MAX_APPLY_INPUT_EVENTS {
        return Err(DecodeError::ApplyInputLimitExceeded);
    }
    let events = decode_counted(dec, count, decode_input_event)?;
    // Trailing and optional: an older sender writes no bytes.
    let quiet_ms = if dec.at_body_end() {
        None
    } else {
        Some(dec.read_u32_be()?)
    };
    Ok(Command::ApplyInput {
        operation_id,
        terminal_id,
        events,
        quiet_ms,
    })
}

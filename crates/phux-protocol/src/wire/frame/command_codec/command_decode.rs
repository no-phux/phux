//! Decoding a `Command` by its tag, one family of tags per function.

use super::{
    COMMAND_TAG_ACQUIRE_INPUT, COMMAND_TAG_APPEND_RESOURCE_OUTPUT, COMMAND_TAG_APPLY_INPUT,
    COMMAND_TAG_ATTACH_RESOURCE, COMMAND_TAG_CLOSE_TAB_RESOURCES, COMMAND_TAG_DETACH_CLIENTS,
    COMMAND_TAG_DETACH_RESOURCE, COMMAND_TAG_GET_FILE, COMMAND_TAG_GET_PERF,
    COMMAND_TAG_GET_SCREEN, COMMAND_TAG_GET_STATE, COMMAND_TAG_GET_TERMINAL_STATE,
    COMMAND_TAG_KILL_RESOURCE, COMMAND_TAG_KILL_RESOURCE_IF, COMMAND_TAG_KILL_RESOURCES,
    COMMAND_TAG_OPEN_LISTENER, COMMAND_TAG_PERF_CONTROL, COMMAND_TAG_PUBLISH_RESOURCE_STATE,
    COMMAND_TAG_PUT_FILE, COMMAND_TAG_RELEASE_INPUT, COMMAND_TAG_REPORT_AGENT_STATE,
    COMMAND_TAG_REPORT_ASKED, COMMAND_TAG_ROUTE_INPUT, COMMAND_TAG_SHUTDOWN,
    COMMAND_TAG_SIGNAL_TERMINAL, COMMAND_TAG_SUBSCRIBE_RESOURCE_EVENTS, COMMAND_TAG_TRANSCRIBE,
    COMMAND_TAG_UPGRADE, Command, DecodeError, Decoder, INPUT_EVENT_TAG_FOCUS, INPUT_EVENT_TAG_KEY,
    INPUT_EVENT_TAG_MOUSE, INPUT_EVENT_TAG_PASTE, IdempotencyKey, InputEvent, InputOperationId,
    KillConditions, KillPrecondition, ListenerTransport, MAX_APPEND_BYTES,
    MAX_APPLY_INPUT_COMMAND_BODY, MAX_APPLY_INPUT_EVENTS, PerfOp, decode_acquire_input_command,
    decode_checkout_command, decode_detach_clients_command, decode_file_upload_id,
    decode_focus_event, decode_get_file_command, decode_get_terminal_state_command,
    decode_key_event, decode_mouse_event, decode_optional_u32, decode_paste_event,
    decode_put_file_command, decode_report_agent_state_command, decode_report_asked_command,
    decode_resource_ids, decode_signal_terminal_command, decode_state_scope,
    decode_subscribe_terminal_events_command, decode_terminal_id,
};
use crate::wire::frame::{
    COMMAND_TAG_AGENT_OFFER, COMMAND_TAG_AGENT_REPLY, COMMAND_TAG_ARRANGEMENT_LOCK,
    COMMAND_TAG_ARRANGEMENT_REPLACE, COMMAND_TAG_CHECKOUT, COMMAND_TAG_CREDENTIALS,
    COMMAND_TAG_DELEGATE_AGENT, COMMAND_TAG_DESCRIBE_API, COMMAND_TAG_FORWARD_CLOSE,
    COMMAND_TAG_FORWARD_OPEN, COMMAND_TAG_FORWARD_READ, COMMAND_TAG_FORWARD_WRITE,
    COMMAND_TAG_GET_CREATION, COMMAND_TAG_GET_ORGANIZATION, COMMAND_TAG_HOST_CHECKLIST,
    COMMAND_TAG_MIRROR, COMMAND_TAG_MIRROR_PROVIDE, COMMAND_TAG_NATIVE_AGENT, COMMAND_TAG_OPEN_URL,
    COMMAND_TAG_OPEN_URL_REPLY, COMMAND_TAG_PRIVACY_STATUS, COMMAND_TAG_REVOKE_DELEGATION,
    COMMAND_TAG_SEND_DOCUMENT_INPUT, COMMAND_TAG_SERVICE_HTTP_CLOSE, COMMAND_TAG_SERVICE_HTTP_OPEN,
    COMMAND_TAG_SERVICE_HTTP_READ, COMMAND_TAG_SESSION_KILL, COMMAND_TAG_SESSION_SET_PROJECT,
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
        COMMAND_TAG_DESCRIBE_API => Ok(Command::DescribeApi),
        COMMAND_TAG_HOST_CHECKLIST => Ok(Command::HostChecklist),
        COMMAND_TAG_PRIVACY_STATUS => Ok(Command::PrivacyStatus),
        COMMAND_TAG_CREDENTIALS => decode_credentials_command(dec),
        COMMAND_TAG_NATIVE_AGENT => decode_native_agent_command(dec),
        COMMAND_TAG_ATTACH_RESOURCE
        | COMMAND_TAG_DETACH_RESOURCE
        | COMMAND_TAG_KILL_RESOURCE
        | COMMAND_TAG_KILL_RESOURCE_IF => decode_terminal_subscription_command(tag, dec),
        COMMAND_TAG_GET_SCREEN
        | COMMAND_TAG_ROUTE_INPUT
        | COMMAND_TAG_APPLY_INPUT
        | COMMAND_TAG_GET_TERMINAL_STATE
        | COMMAND_TAG_SUBSCRIBE_RESOURCE_EVENTS
        | COMMAND_TAG_PUT_FILE
        | COMMAND_TAG_GET_FILE
        | COMMAND_TAG_CHECKOUT
        | COMMAND_TAG_TRANSCRIBE => decode_live_affordance_command(tag, dec, command_body_len),
        COMMAND_TAG_ACQUIRE_INPUT | COMMAND_TAG_RELEASE_INPUT | COMMAND_TAG_SIGNAL_TERMINAL => {
            decode_supervisory_command(tag, dec)
        }
        COMMAND_TAG_REPORT_ASKED | COMMAND_TAG_REPORT_AGENT_STATE => {
            decode_agent_report_command(tag, dec)
        }
        COMMAND_TAG_GET_STATE
        | COMMAND_TAG_KILL_RESOURCES
        | COMMAND_TAG_CLOSE_TAB_RESOURCES
        | COMMAND_TAG_DETACH_CLIENTS
        | COMMAND_TAG_UPGRADE
        | COMMAND_TAG_SHUTDOWN
        | COMMAND_TAG_OPEN_LISTENER
        | COMMAND_TAG_GET_PERF
        | COMMAND_TAG_PERF_CONTROL => decode_session_command(tag, dec),
        COMMAND_TAG_APPEND_RESOURCE_OUTPUT
        | COMMAND_TAG_PUBLISH_RESOURCE_STATE
        | COMMAND_TAG_SEND_DOCUMENT_INPUT => decode_resource_command(tag, dec),
        // The whole organization range, freed `0x2a` included: its
        // field-tagged body is read before the tag is matched, so a freed tag
        // with a malformed body fails as malformed.
        COMMAND_TAG_GET_ORGANIZATION..=COMMAND_TAG_ARRANGEMENT_REPLACE
        | COMMAND_TAG_GET_CREATION
        | crate::wire::frame::COMMAND_TAG_SESSION_ENSURE
        | COMMAND_TAG_DELEGATE_AGENT
        | COMMAND_TAG_REVOKE_DELEGATION
        | COMMAND_TAG_SESSION_KILL
        | COMMAND_TAG_SESSION_SET_PROJECT
        | COMMAND_TAG_ARRANGEMENT_LOCK => crate::wire::frame::org::decode_org_command(tag, dec),
        COMMAND_TAG_SERVICE_HTTP_OPEN
        | COMMAND_TAG_SERVICE_HTTP_READ
        | COMMAND_TAG_SERVICE_HTTP_CLOSE => super::service_http::decode_command(tag, dec),
        COMMAND_TAG_MIRROR | COMMAND_TAG_MIRROR_PROVIDE => super::mirror::decode_command(tag, dec),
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
        crate::wire::frame::COMMAND_TAG_SHARE => decode_share_command(dec),
        _ => Err(unknown_command(tag)),
    }
}

/// A command tag no decoder owns.
pub(in crate::wire) fn unknown_command(tag: u8) -> DecodeError {
    DecodeError::unknown_enum("Command", tag)
}

fn decode_share_command(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    let name = dec.read_str()?.to_owned();
    let bytes = json_body(
        dec,
        crate::share::MAX_SHARE_REQUEST_BYTES,
        DecodeError::ShareLimitExceeded,
    )?;
    let request = crate::share::decode_request(bytes).map_err(|error| match error {
        crate::share::ShareDecodeError::TooLarge => DecodeError::ShareLimitExceeded,
        crate::share::ShareDecodeError::Invalid => DecodeError::InvalidSharePayload,
        crate::share::ShareDecodeError::Unsupported => DecodeError::UnsupportedPayload {
            payload: "ShareRequest",
        },
    })?;
    Ok(Command::Share { name, request })
}

/// Decode `CREDENTIALS`: a JSON `CredentialOp` that must also validate.
fn decode_credentials_command(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    let invalid = || DecodeError::InvalidCredentialPayload;
    let bytes = json_body(dec, crate::credentials::MAX_CREDENTIAL_PAYLOAD, invalid())?;
    let op: crate::credentials::CredentialOp = serde_json::from_slice(bytes)
        .map_err(|error| json_error(&error.to_string(), "CredentialOp", invalid()))?;
    op.validate().map_err(|_| invalid())?;
    Ok(Command::Credentials { op })
}

/// Decode `NATIVE_AGENT`: a strict JSON `NativeRequest`.
fn decode_native_agent_command(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    let bytes = json_body(
        dec,
        crate::native_agent::MAX_NATIVE_PAYLOAD_BYTES,
        DecodeError::NativeAgentLimitExceeded,
    )?;
    let request = crate::native_agent::NativeRequestPayload::decode(bytes).map_err(|message| {
        json_error(
            &message,
            "NativeRequest",
            DecodeError::InvalidNativeAgentPayload,
        )
    })?;
    Ok(Command::NativeAgent { request })
}

/// Read a length-prefixed JSON body, refusing one over `max` bytes with
/// `too_large` before it is parsed.
fn json_body<'a>(
    dec: &mut Decoder<'a>,
    max: usize,
    too_large: DecodeError,
) -> Result<&'a [u8], DecodeError> {
    let bytes = dec.read_bytes()?;
    if bytes.len() > max {
        return Err(too_large);
    }
    Ok(bytes)
}

/// A JSON parse failure as a decode error: a variant or field this build
/// does not know is a newer peer's payload, refused as unsupported; any
/// other failure is `invalid`.
fn json_error(message: &str, payload: &'static str, invalid: DecodeError) -> DecodeError {
    if crate::wire::error::names_unknown_json(message) {
        DecodeError::UnsupportedPayload { payload }
    } else {
        invalid
    }
}

/// Decode the producer verbs `APPEND_RESOURCE_OUTPUT` and
/// `PUBLISH_RESOURCE_STATE`, and the viewer's `SEND_DOCUMENT_INPUT`.
pub(super) fn decode_resource_command(
    tag: u8,
    dec: &mut Decoder<'_>,
) -> Result<Command, DecodeError> {
    let command = match tag {
        COMMAND_TAG_APPEND_RESOURCE_OUTPUT => decode_append_resource_output_command(dec)?,
        COMMAND_TAG_PUBLISH_RESOURCE_STATE => decode_publish_resource_state_command(dec)?,
        crate::wire::frame::COMMAND_TAG_SEND_DOCUMENT_INPUT => Command::SendDocumentInput {
            terminal_id: decode_terminal_id(dec)?,
            intent: crate::wire::frame::DocumentInput::decode(dec)?,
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

/// Decode `APPEND_RESOURCE_OUTPUT`, refusing an empty or over-
/// [`MAX_APPEND_BYTES`] payload before copying it.
pub(super) fn decode_append_resource_output_command(
    dec: &mut Decoder<'_>,
) -> Result<Command, DecodeError> {
    let terminal_id = decode_terminal_id(dec)?;
    let bytes = dec.read_bytes()?;
    if bytes.is_empty() || bytes.len() > MAX_APPEND_BYTES {
        return Err(DecodeError::AppendResourceOutputLimitExceeded);
    }
    Ok(Command::AppendResourceOutput {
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
        },
        COMMAND_TAG_DETACH_RESOURCE => Command::DetachResource {
            terminal_id: decode_terminal_id(dec)?,
        },
        COMMAND_TAG_KILL_RESOURCE => Command::KillResource {
            terminal_id: decode_terminal_id(dec)?,
            operation_id: decode_optional_key(dec)?,
        },
        COMMAND_TAG_KILL_RESOURCE_IF => Command::KillResourceIf {
            terminal_id: decode_terminal_id(dec)?,
            precondition: decode_kill_precondition(dec)?,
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

/// Read a `KILL_RESOURCE_IF` precondition, keeping unknown condition bits so
/// the server can refuse them with a typed error.
pub(super) fn decode_kill_precondition(
    dec: &mut Decoder<'_>,
) -> Result<KillPrecondition, DecodeError> {
    dec.read_record(|dec| {
        let instance = dec.read_option(
            "Option<ServerInstance> tag",
            crate::wire::frame::codec::decode_server_instance,
        )?;
        let conditions = KillConditions::from_bits(dec.read_u8()?);
        Ok(KillPrecondition {
            instance,
            conditions,
        })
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
        COMMAND_TAG_SUBSCRIBE_RESOURCE_EVENTS => decode_subscribe_terminal_events_command(dec)?,
        COMMAND_TAG_PUT_FILE => decode_put_file_command(dec)?,
        COMMAND_TAG_GET_FILE => decode_get_file_command(dec)?,
        crate::wire::frame::COMMAND_TAG_CHECKOUT => decode_checkout_command(dec)?,
        COMMAND_TAG_TRANSCRIBE => Command::Transcribe {
            upload_id: decode_file_upload_id(dec)?,
            terminal_id: decode_terminal_id(dec)?,
        },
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

/// Decode `REPORT_ASKED` (ADR-0036) and `REPORT_AGENT_STATE`.
pub(super) fn decode_agent_report_command(
    tag: u8,
    dec: &mut Decoder<'_>,
) -> Result<Command, DecodeError> {
    let command = match tag {
        COMMAND_TAG_REPORT_ASKED => decode_report_asked_command(dec)?,
        COMMAND_TAG_REPORT_AGENT_STATE => decode_report_agent_state_command(dec)?,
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
        COMMAND_TAG_DETACH_CLIENTS => decode_detach_clients_command(dec)?,
        COMMAND_TAG_UPGRADE => Command::Upgrade,
        COMMAND_TAG_SHUTDOWN => Command::Shutdown,
        COMMAND_TAG_OPEN_LISTENER => decode_open_listener_command(dec)?,
        COMMAND_TAG_GET_PERF => Command::GetPerf {
            reset: dec.read_bool("GetPerf.reset")?,
        },
        // An undefined op is a newer value, refused as unsupported.
        COMMAND_TAG_PERF_CONTROL => {
            let raw = dec.read_u8()?;
            match PerfOp::from_u8(raw) {
                PerfOp::Unknown(_) => return Err(DecodeError::unknown_enum("PerfOp", raw)),
                op => Command::PerfControl { op },
            }
        }
        _ => return Err(unknown_command(tag)),
    };
    Ok(command)
}

/// Decode an `OPEN_LISTENER` body. An unknown transport is a newer value,
/// refused as unsupported; bad ranges decode so the server can refuse them
/// with a message; `0, 0` is any port.
pub(super) fn decode_open_listener_command(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    let raw = dec.read_u8()?;
    let transport = ListenerTransport::from_u8(raw);
    if matches!(transport, ListenerTransport::Unknown(_)) {
        return Err(DecodeError::unknown_enum("ListenerTransport", raw));
    }
    let min = dec.read_u16_be()?;
    let max = dec.read_u16_be()?;
    let linger_secs = dec.read_u32_be()?;
    Ok(Command::OpenListener {
        transport,
        port_range: (min != 0 || max != 0).then_some((min, max)),
        linger_secs,
    })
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
    Ok(Command::ApplyInput {
        operation_id,
        terminal_id,
        events,
    })
}

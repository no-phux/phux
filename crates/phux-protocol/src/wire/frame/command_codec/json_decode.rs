//! JSON command bodies: `SHARE`, `CREDENTIALS`, and `NATIVE_AGENT`.

use super::{Command, DecodeError, Decoder};

pub(super) fn decode_share_command(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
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
pub(super) fn decode_credentials_command(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
    let invalid = || DecodeError::InvalidCredentialPayload;
    let bytes = json_body(dec, crate::credentials::MAX_CREDENTIAL_PAYLOAD, invalid())?;
    let op: crate::credentials::CredentialOp = serde_json::from_slice(bytes)
        .map_err(|error| json_error(&error.to_string(), "CredentialOp", invalid()))?;
    op.validate().map_err(|_| invalid())?;
    Ok(Command::Credentials { op })
}

/// Decode `NATIVE_AGENT`: a strict JSON `NativeRequest`.
pub(super) fn decode_native_agent_command(dec: &mut Decoder<'_>) -> Result<Command, DecodeError> {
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

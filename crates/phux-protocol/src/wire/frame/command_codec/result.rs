//! The `CommandResult` and `CommandValue` codecs.

use super::*;

pub(in crate::wire) fn encode_command_result(result: &CommandResult, enc: &mut Encoder<'_>) {
    match result {
        CommandResult::Ok => enc.write_u8(COMMAND_RESULT_TAG_OK),
        CommandResult::OkWith(value) => {
            enc.write_u8(COMMAND_RESULT_TAG_OK_WITH);
            encode_command_value(value, enc);
        }
        CommandResult::Error { code, message } => {
            enc.write_u8(COMMAND_RESULT_TAG_ERROR);
            enc.write_u16_be(code.as_wire());
            enc.write_str(message);
        }
        CommandResult::Refused(refusal) => {
            enc.write_u8(crate::wire::frame::COMMAND_RESULT_TAG_REFUSED);
            crate::wire::frame::org::encode_refusal(refusal, enc);
        }
        CommandResult::Accepted { operation } => {
            enc.write_u8(crate::wire::frame::COMMAND_RESULT_TAG_ACCEPTED);
            enc.write_raw(operation.as_bytes());
        }
    }
}

pub(in crate::wire) fn decode_command_result(
    dec: &mut Decoder<'_>,
) -> Result<CommandResult, DecodeError> {
    let tag = dec.read_u8()?;
    match tag {
        COMMAND_RESULT_TAG_OK => Ok(CommandResult::Ok),
        // The value ends its field, so an unknown value tag, or any value
        // this build does not know anywhere inside a known value (an
        // arrangement node, a split direction, a bool byte, a JSON field),
        // settles the request instead of failing the frame.
        COMMAND_RESULT_TAG_OK_WITH => settle(decode_command_value(dec), CommandResult::OkWith),
        COMMAND_RESULT_TAG_ERROR => {
            let code = ErrorCode::from_wire_or_unknown(dec.read_u16_be()?);
            let message = dec.read_str()?.to_owned();
            Ok(CommandResult::Error { code, message })
        }
        crate::wire::frame::COMMAND_RESULT_TAG_REFUSED => settle(
            crate::wire::frame::org::decode_refusal(dec),
            CommandResult::Refused,
        ),
        crate::wire::frame::COMMAND_RESULT_TAG_ACCEPTED => {
            let bytes: [u8; 16] = dec.read_array()?;
            let operation = IdempotencyKey::new(bytes).ok_or(DecodeError::InvalidIdempotencyKey)?;
            Ok(CommandResult::Accepted { operation })
        }
        other => Ok(unknown_result("CommandResult", u32::from(other))),
    }
}

/// A decoded result body, or [`unknown_result`] when it failed on a value
/// this build does not know: a `COMMAND_RESULT` always decodes as one, so a
/// consumer waiting on it never hangs. Malformed bytes stay an error.
fn settle<T>(
    decoded: Result<T, DecodeError>,
    wrap: impl FnOnce(T) -> CommandResult,
) -> Result<CommandResult, DecodeError> {
    match decoded {
        Ok(value) => Ok(wrap(value)),
        Err(DecodeError::UnknownEnumValue { field, value }) => Ok(unknown_result(field, value)),
        Err(error) if error.is_unsupported() => Ok(CommandResult::error(
            ErrorCode::UNREADABLE_REPLY,
            format!("reply carried a value this build does not know: {error}"),
        )),
        Err(error) => Err(error),
    }
}

/// The result of a reply whose result tag, value tag, or nested enum value
/// this build does not know: a newer peer's shape. The request settles as an
/// [`ErrorCode::UNREADABLE_REPLY`] error naming the field, never as
/// `Unsupported`: the server answered, so the request may have taken effect.
fn unknown_result(what: &str, tag: u32) -> CommandResult {
    CommandResult::error(
        ErrorCode::UNREADABLE_REPLY,
        format!("reply carried an unknown {what} tag {tag:#04x}"),
    )
}

pub(super) fn encode_command_value(value: &CommandValue, enc: &mut Encoder<'_>) {
    match value {
        CommandValue::CredentialSecrets(values) => {
            enc.write_u8(crate::wire::frame::COMMAND_VALUE_TAG_CREDENTIAL_SECRETS);
            #[allow(
                clippy::expect_used,
                reason = "a string vector has no fallible JSON serialization"
            )]
            let bytes = zeroize::Zeroizing::new(
                serde_json::to_vec(values).expect("credential DTO serialization"),
            );
            enc.write_bytes(&bytes);
        }
        CommandValue::ResourceId(id) => {
            enc.write_u8(COMMAND_VALUE_TAG_RESOURCE_ID);
            encode_terminal_id(id, enc);
        }
        CommandValue::GroupId(id) => {
            enc.write_u8(COMMAND_VALUE_TAG_GROUP_ID);
            enc.write_u32_be(id.get());
        }
        CommandValue::State(snapshot) => {
            enc.write_u8(COMMAND_VALUE_TAG_STATE);
            encode_session_snapshot(snapshot, enc);
        }
        CommandValue::Json(s) => {
            enc.write_u8(COMMAND_VALUE_TAG_JSON);
            enc.write_str(s);
        }
        CommandValue::Bytes(b) => {
            enc.write_u8(COMMAND_VALUE_TAG_BYTES);
            enc.write_bytes(b);
        }
        CommandValue::FileUpload(ack) => {
            enc.write_u8(COMMAND_VALUE_TAG_FILE_UPLOAD);
            enc.write_u64_be(ack.next_offset);
            enc.write_option(ack.path.as_deref(), Encoder::write_str);
        }
        CommandValue::FileChunk(chunk) => {
            enc.write_u8(COMMAND_VALUE_TAG_FILE_CHUNK);
            write_file_chunk(chunk, enc);
        }
        CommandValue::OrganizationPage(page) => {
            enc.write_u8(crate::wire::frame::COMMAND_VALUE_TAG_ORGANIZATION_PAGE);
            crate::wire::frame::org::encode_organization_page(page, enc);
        }
        CommandValue::Arrangement(value) => {
            enc.write_u8(crate::wire::frame::COMMAND_VALUE_TAG_ARRANGEMENT);
            crate::wire::frame::org::encode_arrangement_value(value, enc);
        }
        CommandValue::Committed(committed) => {
            enc.write_u8(crate::wire::frame::COMMAND_VALUE_TAG_COMMITTED);
            crate::wire::frame::org::encode_committed(committed, enc);
        }
        CommandValue::Delegation(delegation) => {
            enc.write_u8(crate::wire::frame::COMMAND_VALUE_TAG_DELEGATION);
            crate::wire::frame::org::encode_delegation(delegation, enc);
        }
        CommandValue::Checkout(answer) => {
            enc.write_u8(crate::wire::frame::COMMAND_VALUE_TAG_CHECKOUT);
            enc.write_bytes(&crate::checkout::encode_answer(answer));
        }
        CommandValue::AgentEndpoint(answer) => {
            enc.write_u8(crate::wire::frame::COMMAND_VALUE_TAG_AGENT_ENDPOINT);
            enc.write_bytes(&crate::agent_endpoint::encode_answer(answer));
        }
        CommandValue::ForwardOpened(id) => {
            enc.write_u8(crate::wire::frame::COMMAND_VALUE_TAG_FORWARD_OPENED);
            enc.write_u64_be(*id);
        }
        CommandValue::ForwardChunk(chunk) => super::forward::encode_chunk(chunk, enc),
        CommandValue::ForwardListener(listener) => {
            super::forward::encode_listener_value(listener, enc);
        }
        CommandValue::ForwardListeners(listeners) => {
            super::forward::encode_listeners_value(listeners, enc);
        }
    }
}

pub(super) fn decode_command_value(dec: &mut Decoder<'_>) -> Result<CommandValue, DecodeError> {
    let tag = dec.read_u8()?;
    match tag {
        COMMAND_VALUE_TAG_RESOURCE_ID => Ok(CommandValue::ResourceId(decode_terminal_id(dec)?)),
        crate::wire::frame::COMMAND_VALUE_TAG_CREDENTIAL_SECRETS => {
            let bytes = dec.read_bytes()?;
            if bytes.len() > crate::credentials::MAX_CREDENTIAL_PAYLOAD {
                return Err(DecodeError::InvalidCredentialPayload);
            }
            let values: crate::credentials::SecretValues =
                serde_json::from_slice(bytes).map_err(|_| DecodeError::InvalidCredentialPayload)?;
            values
                .validate()
                .map_err(|_| DecodeError::InvalidCredentialPayload)?;
            Ok(CommandValue::CredentialSecrets(values))
        }
        COMMAND_VALUE_TAG_GROUP_ID => Ok(CommandValue::GroupId(GroupId::new(dec.read_u32_be()?))),
        COMMAND_VALUE_TAG_STATE => Ok(CommandValue::State(decode_session_snapshot(dec)?)),
        COMMAND_VALUE_TAG_JSON => Ok(CommandValue::Json(dec.read_str()?.to_owned())),
        COMMAND_VALUE_TAG_BYTES => Ok(CommandValue::Bytes(dec.read_bytes()?.to_vec())),
        COMMAND_VALUE_TAG_FILE_UPLOAD => {
            let next_offset = dec.read_u64_be()?;
            let path =
                dec.read_option("FileUploadAck.path tag", |d| Ok(d.read_str()?.to_owned()))?;
            Ok(CommandValue::FileUpload(FileUploadAck {
                next_offset,
                path,
            }))
        }
        COMMAND_VALUE_TAG_FILE_CHUNK => {
            let size = dec.read_u64_be()?;
            let data = dec.read_bytes()?;
            if data.len() > MAX_FILE_UPLOAD_CHUNK {
                return Err(DecodeError::FileUploadLimitExceeded);
            }
            let data = data.to_vec();
            let sha256 = decode_optional_sha256(dec)?;
            Ok(CommandValue::FileChunk(FileChunk { size, data, sha256 }))
        }
        crate::wire::frame::COMMAND_VALUE_TAG_ORGANIZATION_PAGE => {
            Ok(CommandValue::OrganizationPage(Box::new(
                crate::wire::frame::org::decode_organization_page(dec)?,
            )))
        }
        crate::wire::frame::COMMAND_VALUE_TAG_ARRANGEMENT => Ok(CommandValue::Arrangement(
            Box::new(crate::wire::frame::org::decode_arrangement_value(dec)?),
        )),
        crate::wire::frame::COMMAND_VALUE_TAG_COMMITTED => Ok(CommandValue::Committed(Box::new(
            crate::wire::frame::org::decode_committed(dec)?,
        ))),
        crate::wire::frame::COMMAND_VALUE_TAG_DELEGATION => Ok(CommandValue::Delegation(Box::new(
            crate::wire::frame::org::decode_delegation(dec)?,
        ))),
        crate::wire::frame::COMMAND_VALUE_TAG_CHECKOUT => Ok(CommandValue::Checkout(Box::new(
            crate::checkout::decode_answer(dec.read_bytes()?).map_err(checkout_decode_error)?,
        ))),
        crate::wire::frame::COMMAND_VALUE_TAG_AGENT_ENDPOINT => {
            Ok(CommandValue::AgentEndpoint(Box::new(
                crate::agent_endpoint::decode_answer(dec.read_bytes()?)
                    .map_err(endpoint_decode_error)?,
            )))
        }
        crate::wire::frame::COMMAND_VALUE_TAG_FORWARD_OPENED => {
            Ok(CommandValue::ForwardOpened(dec.read_u64_be()?))
        }
        crate::wire::frame::COMMAND_VALUE_TAG_FORWARD_CHUNK => Ok(CommandValue::ForwardChunk(
            super::forward::decode_chunk(dec)?,
        )),
        crate::wire::frame::COMMAND_VALUE_TAG_FORWARD_LISTENER => Ok(
            CommandValue::ForwardListener(Box::new(super::forward::decode_listener(dec)?)),
        ),
        crate::wire::frame::COMMAND_VALUE_TAG_FORWARD_LISTENERS => Ok(
            CommandValue::ForwardListeners(super::forward::decode_listeners(dec)?),
        ),
        other => Err(DecodeError::unknown_enum("CommandValue", other)),
    }
}

// `Option<i32>`: presence byte, then the two's-complement bits as a `u32`.
pub(in crate::wire) fn encode_optional_i32(value: Option<i32>, enc: &mut Encoder<'_>) {
    enc.write_option(value, |e, n| {
        e.write_u32_be(u32::from_be_bytes(n.to_be_bytes()));
    });
}

pub(in crate::wire) fn decode_optional_i32(
    dec: &mut Decoder<'_>,
) -> Result<Option<i32>, DecodeError> {
    dec.read_option("Option<i32> tag", |d| {
        Ok(i32::from_be_bytes(d.read_u32_be()?.to_be_bytes()))
    })
}

const fn endpoint_decode_error(error: crate::agent_endpoint::EndpointDecodeError) -> DecodeError {
    match error {
        crate::agent_endpoint::EndpointDecodeError::TooLarge
        | crate::agent_endpoint::EndpointDecodeError::Invalid => {
            DecodeError::InvalidAgentEndpointPayload
        }
        crate::agent_endpoint::EndpointDecodeError::Unsupported => {
            DecodeError::UnsupportedPayload {
                payload: "EndpointAnswer",
            }
        }
    }
}

/// Write one piece of a file, by itself in protocol 2.
pub(crate) fn write_file_chunk(chunk: &FileChunk, enc: &mut Encoder<'_>) {
    enc.write_u64_be(chunk.size);
    enc.write_bytes(&chunk.data);
    enc.write_option(chunk.sha256.as_ref(), |e, digest| {
        e.write_raw(digest);
    });
}

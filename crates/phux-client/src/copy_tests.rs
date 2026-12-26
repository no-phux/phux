use super::*;
use phux_protocol::wire::frame::UPLOAD_CHUNK_RETRY_TEXT;

fn empty_transfer() -> Transfer {
    Transfer::new(CopyRequest {
        source_host: None,
        source_path: "/tmp/file".into(),
        terminal_id: ResourceId::local(1),
        extension: "bin".into(),
    })
}

#[test]
fn sha256_hex_is_lowercase() {
    let mut digest = [0u8; 32];
    digest[0] = 0x0a;
    digest[31] = 0xff;
    let hex = sha256_hex(&digest);
    assert!(hex.starts_with("0a"));
    assert!(hex.ends_with("ff"));
    assert_eq!(hex.len(), 64);
}

#[test]
fn satellite_link_refusals_are_not_retried() {
    assert!(retries_copy_refusal(
        ErrorCode::ResourceExhausted,
        "retry this chunk"
    ));
    assert!(!retries_copy_refusal(
        ErrorCode::ResourceExhausted,
        "satellite edge link is saturated; retry"
    ));
    assert!(!retries_copy_refusal(
        ErrorCode::ResourceExhausted,
        "operation record full"
    ));
    assert!(!retries_copy_refusal(
        ErrorCode::ResourceExhausted,
        "bulk command capacity"
    ));
}

#[test]
fn an_unsupported_satellite_route_is_named_verbatim() {
    let text = surface(
        ErrorCode::UnsupportedSatelliteRoute,
        "satellite box lacks FILE_DOWNLOAD; nothing was forwarded",
    );
    assert_eq!(
        text,
        "UNSUPPORTED_SATELLITE_ROUTE: satellite box lacks FILE_DOWNLOAD; nothing was forwarded"
    );
    assert_eq!(
        surface(
            ErrorCode::InvalidCommand,
            "file download source is not a regular file"
        ),
        "file download source is not a regular file"
    );
}

#[test]
fn a_busy_upload_worker_is_retried_and_a_quota_refusal_is_not() {
    let mut transfer = empty_transfer();
    let busy = format!("file upload worker budget exhausted; {UPLOAD_CHUNK_RETRY_TEXT}");
    for _ in 1..BUSY_ATTEMPTS {
        assert!(matches!(
            transfer.on_command_error(ErrorCode::ResourceExhausted, &busy),
            Exchange::Backoff
        ));
    }
    match transfer.on_command_error(ErrorCode::ResourceExhausted, &busy) {
        Exchange::Finished(Err(CopyError::Refused { message, .. })) => {
            assert_eq!(
                message,
                format!("upload server stayed busy after {BUSY_ATTEMPTS} tries: {busy}")
            );
        }
        other => panic!("busy cap should stop: {other:?}"),
    }
    let mut transfer = empty_transfer();
    for message in [
        "file upload quota exhausted: it holds 0 bytes and this chunk adds 2 (limit 1)",
        "file upload exceeds the 67108864 byte limit",
    ] {
        match transfer.on_command_error(ErrorCode::ResourceExhausted, message) {
            Exchange::Finished(Err(CopyError::Refused { message: got, .. })) => {
                assert_eq!(got, message);
            }
            other => panic!("permanent refusal was retried: {other:?}"),
        }
    }
}

#[test]
fn a_reconnect_forgets_the_busy_refusal() {
    let mut transfer = empty_transfer();
    transfer.last_refusal = Some((
        ErrorCode::ResourceExhausted,
        format!("file upload worker budget exhausted; {UPLOAD_CHUNK_RETRY_TEXT}"),
    ));
    transfer.note_reconnect();
    assert!(transfer.last_refusal.is_none());
    assert!(transfer.pending.is_none());
}

#[test]
fn an_oversize_file_is_refused_before_any_other_check() {
    let mut transfer = empty_transfer();
    let message = transfer
        .accept(&FileChunk {
            size: MAX_FILE_UPLOAD_SIZE + 1,
            data: vec![0],
            sha256: None,
        })
        .unwrap_err();
    assert!(
        message.contains(&MAX_FILE_UPLOAD_SIZE.to_string()),
        "{message}"
    );
    assert_eq!(transfer.acked, 0);
}

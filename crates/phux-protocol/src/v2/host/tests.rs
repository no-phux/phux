use bytes::Bytes;

use super::{
    FileChunk, FrameKind, MAX_PUT, Put, piece_bytes, put_bytes, read_piece, read_put, read_reply,
    reply_bytes,
};
use crate::wire::frame::{CommandResult, CommandValue, FileUploadAck, TYPE_COMMAND_RESULT};

#[test]
fn a_piece_reads_back() {
    let whole = FileChunk {
        size: 4,
        data: b"ab".to_vec(),
        sha256: Some([7; 32]),
    };
    assert_eq!(read_piece(&piece_bytes(&whole)).ok(), Some(whole));
    let open = FileChunk {
        size: 4,
        data: b"ab".to_vec(),
        sha256: None,
    };
    assert_eq!(read_piece(&piece_bytes(&open)).ok(), Some(open));
    assert!(read_piece(b"no").is_err());
}

#[test]
fn a_put_reads_back_without_copying() -> Result<(), Box<dyn std::error::Error>> {
    let put = Put {
        upload_id: [9; 16],
        offset: 3,
        extension: "bin".to_owned(),
        data: Bytes::from_static(b"ab"),
        sha256: Some([4; 32]),
    };
    let bytes = put_bytes(&put);
    let back = read_put(&bytes)?;
    assert_eq!(back, put);
    let start = bytes.as_ptr() as usize;
    let data = back.data.as_ptr() as usize;
    assert!(data >= start && data + back.data.len() <= start + bytes.len());
    let open = Put {
        sha256: None,
        ..put.clone()
    };
    assert_eq!(read_put(&put_bytes(&open))?, open);
    let mut leftover = put_bytes(&put).to_vec();
    leftover.push(1);
    assert!(read_put(&Bytes::from(leftover)).is_err());
    assert!(read_put(&Bytes::from_static(b"no")).is_err());
    Ok(())
}

#[test]
fn a_put_longer_than_one_part_is_refused() {
    let mut put = Put {
        upload_id: [1; 16],
        offset: 0,
        extension: "bin".to_owned(),
        data: vec![0; MAX_PUT + 1].into(),
        sha256: None,
    };
    assert!(read_put(&put_bytes(&put)).is_err());
    put.data = vec![0; MAX_PUT].into();
    assert!(read_put(&put_bytes(&put)).is_ok());
}

#[test]
fn a_reply_reads_back() {
    let message = FrameKind::CommandResult {
        request_id: 0,
        result: CommandResult::OkWith(CommandValue::FileUpload(FileUploadAck {
            next_offset: 4,
            path: Some("/tmp/up".to_owned()),
        })),
    };
    let back = read_reply(TYPE_COMMAND_RESULT, &reply_bytes(&message));
    assert_eq!(back.ok(), Some(message));
    assert!(read_reply(TYPE_COMMAND_RESULT, b"no").is_err());
}

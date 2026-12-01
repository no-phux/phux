//! `SHARE` request bytes round-trip.

use super::{BytesMut, Command, FrameKind};
use phux_protocol::share::ShareRequest;

#[test]
fn share_ls_round_trips() {
    let frame = FrameKind::Command {
        request_id: 3,
        command: Command::Share {
            name: "notes".to_owned(),
            request: ShareRequest::Ls {
                prefix: "dir".to_owned(),
            },
        },
    };
    let mut buf = BytesMut::new();
    frame.encode(&mut buf);
    let (decoded, rest) = FrameKind::decode(&buf).expect("decode");
    assert!(rest.is_empty());
    assert_eq!(decoded, frame);
}

#[test]
fn share_changes_round_trips() {
    let frame = FrameKind::Command {
        request_id: 4,
        command: Command::Share {
            name: "notes".to_owned(),
            request: ShareRequest::Changes {
                after: 3,
                wait_secs: 60,
                limit: 20,
            },
        },
    };
    let mut buf = BytesMut::new();
    frame.encode(&mut buf);
    let (decoded, rest) = FrameKind::decode(&buf).expect("decode");
    assert!(rest.is_empty());
    assert_eq!(decoded, frame);
}

#[test]
fn share_upload_chunk_round_trips() {
    let frame = FrameKind::Command {
        request_id: 5,
        command: Command::Share {
            name: "notes".to_owned(),
            request: ShareRequest::Write {
                path: "note".to_owned(),
                if_absent: false,
                idempotency_key: Some("retry".to_owned()),
                upload_id: Some("4a8ca9499da140a8900219469c5f2fa1".to_owned()),
                base_rev: None,
                offset: 3,
                data: b"end".to_vec(),
                end: true,
            },
        },
    };
    let mut buf = BytesMut::new();
    frame.encode(&mut buf);
    let (decoded, rest) = FrameKind::decode(&buf).expect("decode");
    assert!(rest.is_empty());
    assert_eq!(decoded, frame);
}

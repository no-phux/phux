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

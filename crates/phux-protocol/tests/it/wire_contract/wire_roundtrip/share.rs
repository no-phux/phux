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

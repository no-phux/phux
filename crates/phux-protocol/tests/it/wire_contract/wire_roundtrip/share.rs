//! `SHARE` request bytes round-trip.

use super::{Command, FrameKind, assert_round_trip};
use phux_protocol::share::ShareRequest;

#[test]
fn share_requests_round_trip() {
    for (request_id, request) in [
        (
            3,
            ShareRequest::Ls {
                prefix: "dir".to_owned(),
            },
        ),
        (
            4,
            ShareRequest::Changes {
                after: 3,
                wait_secs: 60,
                limit: 20,
            },
        ),
        (
            5,
            ShareRequest::Write {
                path: "note".to_owned(),
                if_absent: false,
                idempotency_key: Some("retry".to_owned()),
                upload_id: Some("4a8ca9499da140a8900219469c5f2fa1".to_owned()),
                base_rev: None,
                offset: 3,
                data: b"end".to_vec(),
                end: true,
            },
        ),
    ] {
        assert_round_trip(&FrameKind::Command {
            request_id,
            command: Command::Share {
                name: "notes".to_owned(),
                request,
            },
        });
    }
}

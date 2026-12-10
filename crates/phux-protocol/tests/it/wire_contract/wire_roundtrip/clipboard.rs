//! `CLIPBOARD_*` commands and the `clipboard` event round-trip, and a
//! refusal reason from a newer client reads as `Unavailable`.

use super::{AgentEvent, BytesMut, Command, FrameKind, ResourceId, assert_round_trip};
use phux_protocol::caps::ClientCapabilities;
use phux_protocol::clipboard::{ClipboardOp, ClipboardRefusal};

const fn command(op: ClipboardOp) -> FrameKind {
    FrameKind::Command {
        request_id: 2,
        command: Command::Clipboard {
            terminal_id: ResourceId::local(3),
            op,
        },
    }
}

#[test]
fn every_op_and_both_events_round_trip() {
    let mut ops = vec![
        ClipboardOp::Copy {
            text: String::new(),
        },
        ClipboardOp::Copy {
            text: "héllo\n".to_owned(),
        },
        ClipboardOp::Paste,
    ];
    ops.extend(ClipboardRefusal::ALL.map(|reason| ClipboardOp::Refuse { reason }));
    for op in ops {
        let frame = command(op);
        assert_round_trip(&frame);
    }
    for text in [None, Some(String::new()), Some("x".to_owned())] {
        let frame = FrameKind::Event {
            terminal: Some(ResourceId::local(3)),
            event: AgentEvent::Clipboard { text },
            stamp: None,
        };
        assert_round_trip(&frame);
    }
}

#[test]
fn an_unknown_refusal_reads_as_unavailable() {
    let mut buf = BytesMut::new();
    command(ClipboardOp::Refuse {
        reason: ClipboardRefusal::Declined,
    })
    .encode(&mut buf);
    *buf.last_mut().unwrap() = 0xee;
    let (decoded, _) = FrameKind::decode(&buf).expect("decode");
    assert_eq!(
        decoded,
        command(ClipboardOp::Refuse {
            reason: ClipboardRefusal::Unavailable,
        })
    );
}

#[test]
fn the_hello_offer_round_trips() {
    for offered in [false, true] {
        let frame = FrameKind::Hello {
            client_name: "t".to_owned(),
            protocol_major: 0,
            protocol_minor: 0,
            protocol_patch: 0,
            client_caps: ClientCapabilities::new().with_clipboard(offered),
        };
        assert_round_trip(&frame);
    }
}

//! Metadata reads: refusal versus unset, key round trips, and pipelining.

use super::*;

fn metadata_value(request_id: u32, value: Option<&[u8]>) -> FrameKind {
    FrameKind::MetadataValue {
        request_id,
        value: value.map(<[u8]>::to_vec),
    }
}

fn metadata_against(script: Vec<FrameKind>) -> Reply<Answer<Option<Vec<u8>>>> {
    block_on(async {
        let mut client = scripted(script);
        tokio::time::timeout(
            WEDGE_TIMEOUT,
            client.request_metadata(7, Scope::Resource(ResourceId::local(1)), "k".to_owned()),
        )
        .await
        .expect("the read must resolve")
        .expect("metadata reply")
    })
}

/// A correlated refusal answers a metadata read, and stays distinct from an
/// unset key; an uncorrelated notice is kept.
#[test]
fn metadata_refusal_differs_from_unset_and_notices_are_kept() {
    let reply = metadata_against(vec![refusal(7)]);
    let refused = reply.result().as_ref().expect_err("refused");
    assert_eq!(refused.code, ErrorCode::PermissionDenied);
    let unset = metadata_against(vec![metadata_value(7, None)]);
    assert_eq!(unset.result().as_ref().ok(), Some(&None));
    let notice = FrameKind::Error {
        request_id: None,
        code: ErrorCode::SatelliteUnreachable,
        message: "satellite build-box is unreachable".to_owned(),
    };
    let noted = metadata_against(vec![notice, metadata_value(7, Some(b"v"))]);
    assert_eq!(noted.result().as_ref().ok(), Some(&Some(b"v".to_vec())));
    assert!(matches!(
        noted.interleaved(),
        [FrameKind::Error {
            request_id: None,
            ..
        }]
    ));
}

/// An ssh-agent request that comes ahead of a reply is not the reply's to
/// drop: the next `recv` delivers it.
#[test]
fn an_agent_request_outlives_the_reply_it_came_ahead_of() {
    use phux_protocol::wire::frame::AgentEvent;
    let request = |id| FrameKind::Event {
        terminal: None,
        event: AgentEvent::SshAgentRequest {
            id,
            message: vec![11],
        },
        stamp: None,
    };
    block_on(async {
        let mut client = scripted(vec![request(1), request(2), metadata_value(7, None)]);
        let reply = client
            .request_metadata(7, Scope::Resource(ResourceId::local(1)), "k".to_owned())
            .await
            .expect("reply");
        assert!(reply.interleaved().is_empty());
        for id in [1, 2] {
            assert_eq!(client.recv().await.expect("kept"), request(id));
        }
    });
}

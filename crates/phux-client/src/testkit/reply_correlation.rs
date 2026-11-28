//! The public connection must separate a correlated answer from traffic
//! before and after it, even when other typed answers are on the wire.

use std::fmt::Debug;
use std::time::Duration;

use phux_protocol::ids::{GroupId, ResourceId, SessionId, WindowId};
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, ErrorCode, FrameKind, MoveResult, SpawnResult, StateScope,
};
use phux_protocol::wire::info::SessionSnapshot;
use phux_wire_fixtures::{command_ok, command_value};
use tokio::net::UnixStream;
use tokio::time::timeout;

use super::FrameLink;
use crate::attach::AttachError;
use crate::attach::connection::{Connection, Refusal, Reply};

const REQUEST_ID: u32 = 7;
const FOREIGN_ID: u32 = 8;
const REFUSAL: &str = "request denied";

fn error(request_id: Option<u32>, code: ErrorCode, message: &str) -> FrameKind {
    FrameKind::Error {
        request_id,
        code,
        message: message.to_owned(),
    }
}

/// Rotate two opposite orders and insert the answer at every boundary. This
/// places each unrelated frame on both sides of the answer in multiple orders.
fn schedules<'a>(
    unrelated: &'a [FrameKind],
    answer: &'a FrameKind,
) -> impl Iterator<Item = (Vec<FrameKind>, usize)> + 'a {
    [false, true].into_iter().flat_map(move |reverse| {
        let mut ordered = unrelated.to_vec();
        if reverse {
            ordered.reverse();
        }
        (0..ordered.len()).flat_map(move |rotation| {
            let mut rotated = ordered.clone();
            rotated.rotate_left(rotation);
            (0..=rotated.len()).map(move |index| {
                let mut frames = rotated.clone();
                frames.insert(index, answer.clone());
                (frames, index)
            })
        })
    })
}

#[allow(
    clippy::future_not_send,
    reason = "the client and scripted peer run together on the test's current thread"
)]
async fn assert_reply_schedules<T: Debug + PartialEq>(
    expected_request: &FrameKind,
    unrelated: &[FrameKind],
    answers: [(FrameKind, T); 2],
    request: impl AsyncFn(&mut Connection) -> Result<Reply<T>, AttachError>,
) {
    for (answer, expected_result) in answers {
        for (frames, answer_index) in schedules(unrelated, &answer) {
            let (client, server) = UnixStream::pair().expect("socket pair");
            let client = async {
                let mut client = Connection::from_stream(client);
                let (result, forwarded) = request(&mut client)
                    .await
                    .expect("matching reply must resolve the request")
                    .into_parts();
                assert_eq!(result, expected_result, "script: {frames:?}");
                assert_eq!(
                    forwarded,
                    frames[..answer_index],
                    "return the exact pre-answer frames in order; script: {frames:?}",
                );
                for frame in &frames[answer_index + 1..] {
                    let received = client.recv().await.expect("post-answer frame");
                    assert_eq!(&received, frame, "post-answer order; script: {frames:?}");
                }
                let end = client.recv().await;
                assert!(
                    matches!(end, Err(AttachError::Disconnected)),
                    "post-answer frames must arrive exactly once; got {end:?}",
                );
            };
            // Use the testkit's framed transport directly: ScriptSpec keeps
            // each handler's ordering fixed and cannot insert replies here.
            let peer = async {
                let mut peer = FrameLink::new(server);
                assert_eq!(peer.recv().await.as_ref(), Some(expected_request));
                for frame in &frames {
                    peer.send(frame).await;
                }
                peer.close_output().await;
                assert!(peer.recv().await.is_none(), "only one request is sent");
            };
            timeout(Duration::from_secs(20), async {
                tokio::join!(client, peer)
            })
            .await
            .unwrap_or_else(|_| panic!("exchange wedged; script: {frames:?}"));
        }
    }
}

const fn get_state() -> Command {
    Command::GetState {
        scope: StateScope::Server,
    }
}

#[tokio::test]
async fn command_keeps_interleaved_notices_and_stray_success_replies() {
    // A hub can report an unreachable satellite before answering GET_STATE.
    // Late command and move replies must survive that same wait unchanged.
    let snapshot = CommandValue::State(SessionSnapshot::new(
        SessionId::new(1),
        WindowId::new(2),
        ResourceId::local(3),
    ));
    assert_reply_schedules(
        &FrameKind::Command {
            request_id: REQUEST_ID,
            command: get_state(),
        },
        &[
            command_ok(FOREIGN_ID),
            FrameKind::ResourceMoved {
                request_id: 9,
                result: MoveResult::Ok(ResourceId::local(4)),
            },
            error(Some(10), ErrorCode::InvalidCommand, "foreign refusal"),
            error(None, ErrorCode::UnsupportedSatelliteRoute, "peer offline"),
        ],
        [
            (
                command_value(REQUEST_ID, snapshot.clone()),
                CommandResult::OkWith(snapshot),
            ),
            (
                error(Some(REQUEST_ID), ErrorCode::PermissionDenied, REFUSAL),
                CommandResult::error(ErrorCode::PermissionDenied, REFUSAL),
            ),
        ],
        async |client| client.request(REQUEST_ID, get_state()).await,
    )
    .await;
}

#[tokio::test]
async fn typed_spawn_accepts_its_correlated_refusal_and_keeps_unrelated_frames() {
    // A relay can answer a spawn with ERROR instead of RESOURCE_SPAWNED.
    let spawn = FrameKind::SpawnResource {
        request_id: REQUEST_ID,
        group: GroupId::new(1),
        command: None,
        cwd: None,
        env: None,
        term: None,
        satellite: None,
        owner_terminal: None,
        agent_session: None,
        initial_size: None,
        resource: None,
    };
    let spawned = SpawnResult::Ok(ResourceId::local(3));
    let notice = error(None, ErrorCode::UnsupportedSatelliteRoute, "peer offline");
    assert_reply_schedules(
        &spawn,
        &[
            FrameKind::ResourceSpawned {
                request_id: FOREIGN_ID,
                result: SpawnResult::Ok(ResourceId::local(4)),
            },
            command_ok(9),
            error(Some(10), ErrorCode::InvalidCommand, "foreign refusal"),
            // Each wire occurrence must survive, even with identical payloads.
            notice.clone(),
            notice,
        ],
        [
            (
                FrameKind::ResourceSpawned {
                    request_id: REQUEST_ID,
                    result: spawned.clone(),
                },
                Ok(spawned),
            ),
            (
                error(
                    Some(REQUEST_ID),
                    ErrorCode::UnsupportedSatelliteRoute,
                    REFUSAL,
                ),
                Err(Refusal {
                    code: ErrorCode::UnsupportedSatelliteRoute,
                    message: REFUSAL.to_owned(),
                }),
            ),
        ],
        async |client| client.request_spawn(&spawn).await,
    )
    .await;
}

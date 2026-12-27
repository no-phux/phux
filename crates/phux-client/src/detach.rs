//! `DETACH_CLIENTS` wire primitive for `phux detach` — force-detaching
//! clients from *outside* the attach UI (distinct from `FrameKind::Detach`,
//! which only detaches the sending connection).

/// The `phux detach --json` document and `phux_detach`'s output.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct DetachDocument {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The session detached from; `null` for every client on the server.
    pub session: Option<String>,
    /// How many clients the server disconnected; `0` is success.
    pub detached: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_every_reply_shape() {
        assert_eq!(
            DetachOutcome::from_result(CommandResult::OkWith(CommandValue::Json("3".to_owned()))),
            DetachOutcome::Detached(3)
        );
        assert_eq!(
            DetachOutcome::from_result(CommandResult::OkWith(CommandValue::Json(
                "not-a-number".to_owned()
            ))),
            DetachOutcome::Malformed("not-a-number".to_owned())
        );
        assert_eq!(
            DetachOutcome::from_result(CommandResult::Error {
                code: phux_protocol::wire::frame::ErrorCode::PermissionDenied,
                message: "no".to_owned(),
            }),
            DetachOutcome::Refused("no".to_owned())
        );
        assert!(matches!(
            DetachOutcome::from_result(CommandResult::Ok),
            DetachOutcome::Unexpected(CommandResult::Ok)
        ));
    }

    /// `phux detach wrok --yes` once reported "detached 0 client(s)" and
    /// exit 0: the wire answers an unknown name with 0. A zero for a name
    /// the session list lacks is `NoSuchSession`; a zero for a real,
    /// unattached session stays `Detached(0)`.
    #[tokio::test]
    async fn a_zero_count_for_an_unknown_session_is_no_such_session() {
        use crate::testkit::{ScriptSpec, ScriptedServer};
        use phux_protocol::ids::{ResourceId, SessionId, WindowId};
        use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};

        for (name, expected) in [
            ("work", DetachOutcome::Detached(0)),
            ("wrok", DetachOutcome::NoSuchSession),
        ] {
            let dir = tempfile::tempdir().expect("temp dir");
            let socket = dir.path().join("phux.sock");
            let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
            let snapshot =
                SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
                    .with_sessions(vec![SessionInfo::new(SessionId::new(1), "work")]);
            let spec = ScriptSpec::new().detach_result(0).state(snapshot);
            let server = tokio::spawn(async move { ScriptedServer::accept(&listener, spec).await });

            let mut conn = Connection::connect(&socket).await.expect("connect");
            let (outcome, _) = detach_clients(&mut conn, 1, Some(name.to_owned()))
                .await
                .expect("scripted server answers");
            drop(conn);
            server.await.expect("scripted server task");
            assert_eq!(outcome, expected, "{name}");
        }
    }

    /// The session rides the frame verbatim, and an interleaved degradation
    /// notice reaches the caller beside the classified count.
    #[tokio::test]
    async fn detach_clients_sends_the_frame_and_keeps_degradation_notices() {
        use crate::testkit::{ScriptSpec, ScriptedServer};
        use phux_protocol::wire::frame::FrameKind;

        const NOTICE: &str = "satellite build-box is unreachable: link is down";
        let dir = tempfile::tempdir().expect("temp dir");
        let socket = dir.path().join("phux.sock");
        let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
        let spec = ScriptSpec::new()
            .degradation_notice(NOTICE)
            .detach_result(3);
        let server = tokio::spawn(async move { ScriptedServer::accept(&listener, spec).await });

        let mut conn = Connection::connect(&socket).await.expect("connect");
        let (outcome, degradation) = detach_clients(&mut conn, 1, Some("work".to_owned()))
            .await
            .expect("scripted server answers");
        drop(conn);
        let seen = server.await.expect("scripted server task");

        assert_eq!(outcome, DetachOutcome::Detached(3));
        assert_eq!(degradation.notices(), [NOTICE.to_owned()]);
        assert!(
            seen.iter().any(|frame| matches!(
                frame,
                FrameKind::Command {
                    command: Command::DetachClients { session: Some(s) },
                    ..
                } if s == "work"
            )),
            "sent {seen:?}"
        );
    }
}

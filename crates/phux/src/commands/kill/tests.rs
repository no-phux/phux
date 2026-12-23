use super::{REMOTE_SHUTDOWN_REFUSAL, run_kill, run_request, summary_line};
use crate::commands::confirm;
use crate::commands::server_target::ServerSpec;

/// `kill --server --remote` is refused before any dial, with exit 2 and
/// the reason named: the server only accepts SHUTDOWN locally.
#[test]
fn kill_server_refuses_a_remote_target_before_dialing() {
    let spec = ServerSpec {
        socket: None,
        remote: Some("mini".to_owned()),
    };
    assert_eq!(
        run_request(None, true, None, false, false, spec),
        std::process::ExitCode::from(2)
    );
    assert!(REMOTE_SHUTDOWN_REFUSAL.contains("local-socket only"));
    assert!(REMOTE_SHUTDOWN_REFUSAL.contains("phux kill --remote HOST NAME"));
}

/// ADR-0128: a kill needs `--yes` when nobody can be asked. Without it,
/// on a non-terminal stdin, the verb exits 2 and closes nothing; a
/// target that names nothing is said first, as `no such target` (exit 1).
#[tokio::test]
async fn kill_without_yes_names_a_miss_first_and_never_closes() -> Result<(), String> {
    use phux_client::testkit::{OrgFixture, ScriptSpec, serve_one};
    use phux_protocol::wire::frame::{Command, FrameKind, SessionLifetime};
    let attempt = |target: &'static str| async move {
        let dir = tempfile::tempdir().map_err(|err| err.to_string())?;
        let mut fixture = OrgFixture::new();
        fixture.session("work", SessionLifetime::Persistent);
        let (socket, server) = serve_one(dir.path(), ScriptSpec::new().organization(fixture));
        let code = tokio::task::spawn_blocking(move || {
            let spec = ServerSpec {
                socket: Some(socket),
                remote: None,
            };
            run_kill(target, None, false, spec, |action| {
                confirm::consent(false, false, action, || None)
            })
        })
        .await
        .map_err(|err| err.to_string())?;
        let frames = server.await.map_err(|err| err.to_string())?;
        let closes = frames
            .iter()
            .filter(|frame| {
                matches!(
                    frame,
                    FrameKind::Command {
                        command: Command::SessionKill { .. }
                            | Command::KillResource { .. }
                            | Command::KillResources { .. },
                        ..
                    }
                )
            })
            .count();
        Ok::<_, String>((code, closes))
    };
    let (missing, closes) = attempt("nosuch").await?;
    if missing != std::process::ExitCode::FAILURE || closes != 0 {
        return Err(format!("nosuch: {missing:?}, {closes} closes"));
    }
    let (unconfirmed, closes) = attempt("work").await?;
    if unconfirmed != std::process::ExitCode::from(confirm::NOT_CONFIRMED) || closes != 0 {
        return Err(format!("work: {unconfirmed:?}, {closes} closes"));
    }
    Ok(())
}

#[test]
fn a_session_kill_reports_one_summary_line() {
    assert_eq!(
        summary_line(12, "work"),
        "close accepted for 12 terminals in work\n"
    );
    assert_eq!(
        summary_line(1, "work"),
        "close accepted for 1 terminal in work\n"
    );
    assert_eq!(summary_line(0, "parked"), "deleted empty session parked\n");
}

#[tokio::test]
async fn json_kill_does_not_exit_success_for_an_unreadable_session_outcome() {
    use phux_client::testkit::{OrgFixture, ScriptSpec, serve_one};
    use phux_protocol::wire::frame::{
        Command, CommandResult, ErrorCode, FrameKind, SessionLifetime,
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let mut fixture = OrgFixture::new();
    fixture.session("work", SessionLifetime::Persistent);
    let spec = ScriptSpec::new()
        .organization(fixture)
        .mutation_reply(CommandResult::Error {
            code: ErrorCode::UNREADABLE_REPLY,
            message: "unreadable close outcome".into(),
        });
    let (socket, server) = serve_one(dir.path(), spec);
    let code = tokio::task::spawn_blocking(move || {
        run_request(
            Some("work".into()),
            false,
            None,
            true,
            true,
            ServerSpec {
                socket: Some(socket),
                remote: None,
            },
        )
    })
    .await
    .expect("CLI");
    assert_eq!(code, std::process::ExitCode::from(2));
    let frames = server.await.expect("server");
    assert_eq!(
        frames
            .iter()
            .filter(|frame| matches!(
                frame,
                FrameKind::Command {
                    command: Command::SessionKill { .. },
                    ..
                }
            ))
            .count(),
        1,
        "no fresh-id retry"
    );
}

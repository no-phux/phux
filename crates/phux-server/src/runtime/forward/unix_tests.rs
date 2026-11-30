use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use tokio::net::UnixListener;

use super::slots::Forwards;
use super::{DIAL_DEADLINE, Target, admit_open_unix, connect, read, unix_target, write};
use crate::runtime::commands::CommandContext;
use crate::state::{ClientId, SharedState};

fn code(result: &CommandResult) -> ErrorCode {
    match result {
        CommandResult::Error { code, .. } => *code,
        other => panic!("expected an error, got {other:?}"),
    }
}

#[test]
fn a_unix_target_is_only_a_path_the_allow_list_spells_exactly() {
    let allow = ["/run/app.sock".to_owned(), "db.internal:5432".to_owned()];
    assert_eq!(
        unix_target("/run/app.sock", &allow).unwrap(),
        Target::Unix("/run/app.sock".to_owned())
    );
    // No default socket, and no other spelling of a listed one: the path is
    // compared as text, never resolved.
    for path in [
        "/run/other.sock",
        "/run//app.sock",
        "/run/./app.sock",
        "/run/x/../app.sock",
        "/run/app.sock/",
        "db.internal:5432",
    ] {
        let refused = unix_target(path, &allow);
        assert!(refused.is_err(), "{path}");
    }
    assert_eq!(
        code(&unix_target("/run/app.sock", &[]).unwrap_err()),
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        code(&unix_target("run/app.sock", &["run/app.sock".to_owned()]).unwrap_err()),
        ErrorCode::InvalidCommand,
        "only an absolute path"
    );
}

/// A listed socket is carried like a TCP target: bytes both ways through
/// the same leases.
#[tokio::test]
async fn bytes_cross_a_listed_unix_socket_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let audit = tempfile::tempdir().unwrap();
    crate::audit::capture_for_test(audit.path(), crate::audit::ROTATE_BYTES);
    let path = dir.path().join("echo.sock");
    let listener = UnixListener::bind(&path).unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut rd, mut wr) = stream.split();
                let _ = tokio::io::copy(&mut rd, &mut wr).await;
            });
        }
    });
    let path = path.to_str().unwrap().to_owned();
    let (out_tx, _out_rx) = tokio::sync::mpsc::channel(1);
    let ctx = CommandContext::for_test(&SharedState::new(), ClientId(7), &out_tx);
    let forwards = Forwards::default();
    let dial = admit_open_unix(&forwards, &path, std::slice::from_ref(&path)).unwrap();
    assert_eq!(dial.label, format!("unix:{path}"));
    let opened = super::open(
        &ctx,
        dial.reservation,
        dial.label,
        dial.action,
        connect(dial.target),
        DIAL_DEADLINE,
    )
    .await;
    let CommandResult::OkWith(CommandValue::ForwardOpened(id)) = opened else {
        panic!("open failed: {opened:?}");
    };
    let lease = forwards.lease_write(id).unwrap();
    assert_eq!(write(&ctx, lease, b"ping", true).await, CommandResult::Ok);
    let mut echoed = Vec::new();
    loop {
        let lease = forwards.lease_read(id).unwrap();
        let CommandResult::OkWith(CommandValue::ForwardChunk(chunk)) =
            read(&ctx, lease, 1024, std::time::Duration::from_secs(10)).await
        else {
            panic!("read failed");
        };
        echoed.extend(chunk.bytes);
        if chunk.eof {
            break;
        }
    }
    assert_eq!(echoed, b"ping");
    crate::audit::release_test_capture();

    // Audited as the command it was, with the path it reached.
    let raw = std::fs::read_to_string(audit.path().join(crate::audit::LOG_FILE)).unwrap();
    let opened: serde_json::Value = serde_json::from_str(raw.lines().next().unwrap()).unwrap();
    assert_eq!(opened["kind"], "forward.open");
    assert_eq!(opened["action"], "FORWARD_OPEN_UNIX");
    assert_eq!(opened["target"], format!("unix:{path}"));
}

//! `AGENT_SESSION_ENDPOINT` over the production dispatch loop: the server
//! reads the registration under the pane program's own `XDG_STATE_HOME`,
//! answers a live loopback endpoint with its credential, and refuses a
//! provider without endpoint data, a missing file, an unknown id, and a
//! resource that is not an agent session.

use std::time::Duration;

use phux_protocol::agent_endpoint::{EndpointAnswer, EndpointAuth, EndpointRefusalCode};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode, SpawnResource};
use phux_server_testkit::{Spawn, assert_command_error, command};
use tokio::net::UnixStream;

use crate::common::{demo, spawn_kind, spawned};

/// Set for the pane program [`pane_program`] runs as.
const CHILD_ENV: &str = "PHUX_TEST_ENDPOINT_PANE";

/// Not a test of its own: the program the live test runs in a pane, a
/// third-party binary so macOS lets the server read its environment. It
/// waits for Enter.
#[test]
#[ignore = "runs only as the pane program of the live test"]
fn pane_program() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let _ = std::io::stdin().read_line(&mut String::new());
}

async fn endpoint_of(stream: &mut UnixStream, request_id: u32, id: &ResourceId) -> CommandResult {
    command(
        stream,
        request_id,
        Command::AgentSessionEndpoint {
            agent_session_id: id.clone(),
        },
    )
    .await
}

fn answer(result: CommandResult) -> EndpointAnswer {
    match result {
        CommandResult::OkWith(CommandValue::AgentEndpoint(answer)) => *answer,
        other => panic!("expected an endpoint answer, got {other:?}"),
    }
}

const fn code(answer: &EndpointAnswer) -> Option<EndpointRefusalCode> {
    match answer {
        EndpointAnswer::Refused(refusal) => Some(refusal.code),
        EndpointAnswer::Endpoint(_) => None,
    }
}

#[test]
fn an_opencode_session_answers_its_registered_endpoint() {
    phux_server_testkit::run_local(async {
        let (server, mut owner) = demo(|_| {}).await;
        let state = tempfile::tempdir().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = state.path().join("opencode");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("service.json");
        let registration = serde_json::json!({
            "url": format!("http://127.0.0.1:{port}"),
            "pid": std::process::id(),
            "password": "pw-live-test",
        });
        std::fs::write(&file, registration.to_string()).unwrap();

        let exe = std::env::current_exe().unwrap();
        let exe = exe.to_str().unwrap();
        let spawn = Spawn {
            env: Some(vec![
                (CHILD_ENV.to_owned(), "1".to_owned()),
                (
                    "XDG_STATE_HOME".to_owned(),
                    state.path().display().to_string(),
                ),
            ]),
            ..Spawn::command(&[
                exe,
                "--exact",
                "agent_endpoint::pane_program",
                "--ignored",
                "--test-threads=1",
            ])
        };
        let parent = spawned(&mut owner, 1, spawn).await;
        let opencode = spawn_kind(
            &mut owner,
            2,
            SpawnResource::agent_session(parent.clone(), "opencode"),
        )
        .await;
        let claude = spawn_kind(
            &mut owner,
            3,
            SpawnResource::agent_session(parent.clone(), "claude"),
        )
        .await;

        // The program may still be starting: ask until its environment is
        // the one the pane was given.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let mut request_id = 10;
        let found = loop {
            request_id += 1;
            let found = answer(endpoint_of(&mut owner, request_id, &opencode).await);
            if code(&found).is_none() || tokio::time::Instant::now() > deadline {
                break found;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let EndpointAnswer::Endpoint(endpoint) = &found else {
            panic!("an endpoint, got {found:?}");
        };
        assert_eq!(endpoint.provider, "opencode");
        assert_eq!(endpoint.url, format!("http://127.0.0.1:{port}"));
        assert_eq!(endpoint.port, port);
        let EndpointAuth::Basic { username, password } = &endpoint.auth else {
            panic!("basic auth, got {:?}", endpoint.auth);
        };
        assert_eq!(username, "opencode");
        assert_eq!(password.expose(), "pw-live-test");
        assert!(!format!("{found:?}").contains("pw-live-test"));

        let other = answer(endpoint_of(&mut owner, 100, &claude).await);
        assert_eq!(code(&other), Some(EndpointRefusalCode::NoEndpoint));

        drop(listener);
        let closed = answer(endpoint_of(&mut owner, 101, &opencode).await);
        assert_eq!(code(&closed), Some(EndpointRefusalCode::Stale));

        std::fs::remove_file(&file).unwrap();
        let missing = answer(endpoint_of(&mut owner, 102, &opencode).await);
        assert_eq!(code(&missing), Some(EndpointRefusalCode::Missing));

        let unknown = endpoint_of(&mut owner, 103, &ResourceId::local(999_999)).await;
        assert_command_error(&unknown, ErrorCode::NotFound);
        let terminal = endpoint_of(&mut owner, 104, &parent).await;
        assert_command_error(&terminal, ErrorCode::InvalidCommand);

        drop(owner);
        server.stop().await;
    });
}

use super::session_runtime::{fixture, request};
use phux_plugin::wire::{Capability, Effect, EffectReply, EffectResult, EffectValue};
use phux_plugin::{ActionSession, SessionOutcome, SessionOutput, start_action_session};
use std::time::Duration;

async fn finish_promptly(session: &mut ActionSession) -> SessionOutput {
    tokio::time::timeout(Duration::from_secs(2), session.finish())
        .await
        .expect(
            "direct-child exit must retire within two seconds, not the normal ten-second deadline",
        )
        .expect("cleanup completion")
}

fn assert_recorded_processes_stopped(directory: &tempfile::TempDir) {
    let pids =
        std::fs::read_to_string(directory.path().join("owned.pids")).expect("recorded owned PIDs");
    for pid in pids.split_whitespace() {
        let output = std::process::Command::new("ps")
            .args(["-p", pid, "-o", "stat="])
            .output()
            .expect("inspect only recorded PID");
        let state = String::from_utf8_lossy(&output.stdout);
        assert!(
            state.trim().is_empty() || state.trim_start().starts_with('Z'),
            "owned descendant {pid} remains running: {state}"
        );
    }
}

fn assert_recorded_leader_reaped(directory: &tempfile::TempDir) {
    let pid = std::fs::read_to_string(directory.path().join("owned.pids"))
        .expect("recorded leader")
        .trim()
        .parse::<u32>()
        .expect("one numeric PID");
    let output = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .expect("inspect only recorded leader");
    assert_eq!(
        output.status.code(),
        Some(1),
        "leader still exists: {output:?}"
    );
    assert!(output.stdout.is_empty(), "leader still exists: {output:?}");
}

#[tokio::test]
async fn child_death_with_inherited_pipes_retires_promptly() {
    let (directory, config) = fixture(
        r#"
read hello
sleep 30 & descendant=$!
printf '%s %s\n' "$$" "$descendant" > owned.pids
printf 'direct child failure detail\n' >&2
exit 7
"#,
    );
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    let output = finish_promptly(&mut session).await;
    assert_eq!(output.outcome, SessionOutcome::Failed, "{output:?}");
    assert_eq!(output.exit_code, Some(7));
    assert!(output.diagnostics.contains("direct child failure detail"));
    assert!(session.is_retired());
    assert_recorded_processes_stopped(&directory);
}

#[tokio::test]
async fn child_death_with_inherited_pipes_retires_pending_effects() {
    let (directory, config) = fixture(
        r#"
read hello
sleep 30 & descendant=$!
printf '%s %s\n' "$$" "$descendant" > owned.pids
printf '%s\n' '{"type":"request","id":1,"effect":{"effect":"notify","message":"ready"}}'
while [ ! -f exit.now ]; do sleep 0.01; done
exit 7
"#,
    );
    let mut session =
        start_action_session(&config, &request(), &[Capability::ClientNotify]).expect("start");
    let pending = session.next_request().await.expect("pending UI effect");
    std::fs::write(directory.path().join("exit.now"), "exit").expect("let owned child exit");
    let output = tokio::time::timeout(Duration::from_secs(2), async {
        while !session.is_retired() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Fences apply before the owning UI waits for terminal completion.
        assert!(session.try_next_request().is_err());
        assert!(
            session
                .try_reply(EffectReply {
                    id: pending.id,
                    result: EffectResult::Success {
                        value: EffectValue::Notified
                    }
                })
                .is_err()
        );
        session.finish().await.expect("cleanup completion")
    })
    .await
    .expect("pending effects must retire promptly after direct-child exit");
    assert_eq!(output.outcome, SessionOutcome::Failed, "{output:?}");
    assert_eq!(output.exit_code, Some(7));
    assert_recorded_processes_stopped(&directory);
}

#[tokio::test]
async fn buffered_complete_and_exit_zero_races_still_complete() {
    let (_directory, config) = fixture(
        "read hello; printf '%s\\n' '{\"type\":\"complete\",\"message\":\"buffered success\"}'; exit 0",
    );
    for _ in 0..16 {
        let mut session = start_action_session(&config, &request(), &[]).expect("start");
        let output = finish_promptly(&mut session).await;
        assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
        assert_eq!(output.exit_code, Some(0));
        assert_eq!(output.message, "buffered success");
    }
}

#[tokio::test]
async fn direct_exit_does_not_hide_buffered_trailing_protocol_failure() {
    let (directory, config) = fixture(
        "read hello; printf '%s\\n' \"$$\" > owned.pids; \
         printf '%s\\n' '{\"type\":\"complete\"}' '{\"type\":\"complete\"}'; exit 0",
    );
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    let output = finish_promptly(&mut session).await;
    assert_eq!(output.outcome, SessionOutcome::Failed, "{output:?}");
    // Rejecting the trailing frame may kill the child before its `exit 0`.
    // Both schedules must preserve the failure and reap the recorded process.
    // The exit-first branch has its own retirement-gated supervision test.
    assert!(matches!(output.exit_code, None | Some(0)), "{output:?}");
    assert!(
        output
            .diagnostics
            .contains("unexpected frame after complete"),
        "{output:?}"
    );
    assert!(session.is_retired());
    assert_recorded_leader_reaped(&directory);
}

#[tokio::test]
async fn path_query_needles_are_forwarded_literally_without_replacing_captured_host() {
    let (_directory, config) = fixture(
        r#"
read -r hello
printf '%s\n' "$hello" >&2
i=1
for needle in '/' '../' '~/' 'src/../../'; do
  printf '{"type":"request","id":%s,"effect":{"effect":"list_paths","query":"%s"}}\n' "$i" "$needle"
  read reply
  i=$((i+1))
done
printf '%s\n' '{"type":"complete"}'
"#,
    );
    let mut captured = request();
    captured.context.target.host = Some("captured-remote-host".into());
    captured.context.target.route = Some("captured-route".into());
    let mut session =
        start_action_session(&config, &captured, &[Capability::PathsRead]).expect("start");
    for needle in ["/", "../", "~/", "src/../../"] {
        let pending = session.next_request().await.expect("literal search needle");
        assert_eq!(
            pending.effect,
            Effect::ListPaths {
                query: needle.into()
            }
        );
        session
            .reply(EffectReply {
                id: pending.id,
                result: EffectResult::Success {
                    value: EffectValue::Paths {
                        paths: Vec::new(),
                        truncated: false,
                    },
                },
            })
            .await
            .expect("reply");
    }
    let output = finish_promptly(&mut session).await;
    assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
    let hello: serde_json::Value =
        serde_json::from_str(output.diagnostics.trim()).expect("captured hello");
    assert_eq!(
        hello["context"],
        serde_json::to_value(&captured.context).expect("unchanged captured context")
    );
    // Root/cwd stays private to the frontend's authorized search operation;
    // producer forwarding performs no path resolution or root extraction.
}

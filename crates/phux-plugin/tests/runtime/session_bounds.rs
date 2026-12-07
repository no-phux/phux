use super::session_runtime::{fixture, fixture_with_reply_probe, request};
use phux_plugin::wire::{Capability, EffectReply, EffectResult, EffectValue};
use phux_plugin::{SessionOutcome, start_action_session};
use std::time::Duration;

#[tokio::test]
async fn partial_pipeline_is_not_discarded_when_an_adapter_reply_arrives() {
    let (_directory, config) = fixture(
        r#"
read hello
printf '%s\n' '{"type":"request","id":1,"effect":{"effect":"notify","message":"ready"}}'
printf '{"type":'
printf 'ready' > partial.ready
read reply
printf '"complete"}\n'
"#,
    );
    let mut session =
        start_action_session(&config, &request(), &[Capability::ClientNotify]).expect("start");
    session.next_request().await.expect("pending effect");
    // Wait until the child has definitely written the partial second frame.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !config
        .parent()
        .expect("parent")
        .join("partial.ready")
        .exists()
    {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(10)).await;
    session
        .reply(EffectReply {
            id: 1,
            result: EffectResult::Success {
                value: EffectValue::Notified,
            },
        })
        .await
        .expect("queued reply");
    let output = session.finish().await.expect("cleanup");
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert!(
        output.diagnostics.contains("pipelined a partial frame"),
        "{output:?}"
    );
}

#[tokio::test]
async fn invalid_success_value_never_reaches_the_child() {
    let (_directory, config) = fixture_with_reply_probe(
        r#"
read hello
printf '%s\n' '{"type":"request","id":1,"effect":{"effect":"pick","title":"Pick","items":[{"id":"real","label":"Real"}]}}'
"#,
        "reply leaked",
    );
    let mut session =
        start_action_session(&config, &request(), &[Capability::ClientPick]).expect("start");
    session.next_request().await.expect("pending");
    session
        .reply(EffectReply {
            id: 1,
            result: EffectResult::Success {
                value: EffectValue::Pick {
                    id: "fabricated".into(),
                },
            },
        })
        .await
        .expect("queue");
    let output = session.finish().await.expect("cleanup");
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert!(output.diagnostics.contains("does not match pending effect"));
    assert!(!output.diagnostics.contains("reply leaked"));
}

#[tokio::test]
async fn oversized_adapter_replies_fail_before_logging_or_child_delivery() {
    let (_directory, config) = fixture_with_reply_probe(
        "read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"input\",\"title\":\"Input\"}}'",
        "oversized reply leaked",
    );
    let mut session =
        start_action_session(&config, &request(), &[Capability::ClientInput]).expect("start");
    session.next_request().await.expect("input request");
    session
        .reply(EffectReply {
            id: 1,
            result: EffectResult::Success {
                value: EffectValue::Input {
                    text: "x".repeat(100_000),
                },
            },
        })
        .await
        .expect("queued owned reply");
    let output = session.finish().await.expect("bounded failure");
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert!(
        output
            .diagnostics
            .contains("host reply exceeds frame limit")
    );
    assert!(!output.diagnostics.contains("oversized reply leaked"));
    assert!(output.diagnostics.len() < 10_000);
}

#[tokio::test]
async fn retired_sessions_never_deliver_queued_effects_or_accept_late_replies() {
    let (_directory, config) = fixture(
        "read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"notify\",\"message\":\"queued\"}}' '{\"type\":\"complete\"}'; sleep 30",
    );
    let mut session =
        start_action_session(&config, &request(), &[Capability::ClientNotify]).expect("start");
    let output = session.finish().await.expect("failed pipeline cleanup");
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert!(session.is_retired());
    assert!(
        session.try_next_request().is_err(),
        "queued stale effect must be hidden"
    );
    assert!(session.next_request().await.is_none());
    assert!(
        session
            .try_reply(EffectReply {
                id: 1,
                result: EffectResult::Success {
                    value: EffectValue::Notified
                }
            })
            .is_err()
    );
}

#[tokio::test]
async fn cancellation_before_worker_launch_is_immediate_and_does_not_spawn() {
    let (directory, config) = fixture("touch should-not-start; sleep 30");
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    session.cancel();
    assert!(session.is_retired());
    assert!(session.next_request().await.is_none());
    let output = session.finish().await.expect("cancellation");
    assert_eq!(output.outcome, SessionOutcome::Cancelled);
    assert!(!directory.path().join("should-not-start").exists());
}

async fn failed_headless(script: &str, expected: &str) {
    let (_directory, config) = fixture(script);
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    let output = session.finish().await.expect("bounded failure");
    assert_eq!(output.outcome, SessionOutcome::Failed, "{output:?}");
    assert!(output.diagnostics.contains(expected), "{output:?}");
}

#[tokio::test]
async fn request_count_and_cumulative_stdout_are_bounded_separately_from_frame_size() {
    failed_headless(
        r#"
read hello
i=1
while [ "$i" -le 129 ]; do
  printf '{"type":"request","id":%s,"effect":{"effect":"read_panes"}}\n' "$i"
  read reply || exit 0
  i=$((i+1))
done
"#,
        "at most 128",
    )
    .await;
    failed_headless(
        r#"
read hello
text=$(head -c 60000 /dev/zero | tr '\000' x)
i=1
while [ "$i" -le 20 ]; do
  printf '{"type":"request","id":%s,"effect":{"effect":"notify","message":"%s"}}\n' "$i" "$text"
  read reply || exit 0
  i=$((i+1))
done
"#,
        "output/frame limit exceeded",
    )
    .await;
}

#[tokio::test]
async fn picker_row_and_resize_limits_fail_before_adapter_delivery() {
    let items: Vec<_> = (0..257)
        .map(|index| serde_json::json!({"id": index.to_string(), "label": "item"}))
        .collect();
    let frame = serde_json::json!({"type":"request","id":1,"effect":{"effect":"pick","title":"Pick","items":items}});
    failed_headless(
        &format!("read hello; printf '%s\\n' '{frame}'; read reply"),
        "too many picker items",
    )
    .await;
    failed_headless("read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"resize_pane\",\"direction\":\"left\",\"amount\":0}}'; read reply", "resize amount must be 1..=100").await;
}

#[tokio::test]
async fn all_structured_non_success_replies_round_trip_without_fabricating_success() {
    let (_directory, config) = fixture(
        r#"
read hello
i=1
while [ "$i" -le 6 ]; do
  printf '{"type":"request","id":%s,"effect":{"effect":"notify","message":"test"}}\n' "$i"
  read reply || exit 1
  printf '%s\n' "$reply" >&2
  i=$((i+1))
done
printf '%s\n' '{"type":"complete"}'
"#,
    );
    let mut session =
        start_action_session(&config, &request(), &[Capability::ClientNotify]).expect("start");
    let results = [
        EffectResult::Cancelled {
            reason: "cancelled".into(),
        },
        EffectResult::Unsupported {
            reason: "unsupported".into(),
        },
        EffectResult::Refused {
            reason: "refused".into(),
        },
        EffectResult::Stale {
            reason: "stale".into(),
        },
        EffectResult::UnknownDelivery {
            reason: "unknown".into(),
        },
        EffectResult::ProtocolFailure {
            reason: "protocol".into(),
        },
    ];
    for (index, result) in results.iter().enumerate() {
        let pending = session.next_request().await.expect("request");
        assert_eq!(pending.id, u64::try_from(index + 1).expect("ID"));
        session
            .reply(EffectReply {
                id: pending.id,
                result: result.clone(),
            })
            .await
            .expect("reply");
    }
    let output = session.finish().await.expect("completion");
    assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
    let returned: Vec<_> = output
        .diagnostics
        .lines()
        .map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).expect("reply JSON");
            serde_json::from_value::<EffectResult>(value["result"].clone()).expect("typed result")
        })
        .collect();
    assert_eq!(returned, results);
}

#[tokio::test]
async fn child_death_is_not_reported_as_a_successful_session() {
    let (_directory, config) = fixture("read hello; printf 'child diagnostic' >&2; exit 7");
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    let output = session.finish().await.expect("completion");
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert_eq!(output.exit_code, Some(7));
    assert!(output.diagnostics.contains("child diagnostic"));
    let record =
        phux_plugin::run_log::RunRecord::from_session("test.stdio", "probe", &[], 1, &output);
    assert!(!record.succeeded());
    assert!(record.error.is_some());
}

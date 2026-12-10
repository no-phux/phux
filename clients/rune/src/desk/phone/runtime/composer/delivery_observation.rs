//! Real wire receipts distinguish a guarded clear from an ambiguous execution.
use super::*;
use phux_protocol::wire::frame::{CommandResult, ErrorCode};
use serde_json::{Value, json};

const SECRET: &str = "PRIVATE-DRAFT-SENTINEL";

fn observation(rt: &Runtime<Desk>) -> Value {
    crate::mobile::report(rt, 1, "")["composer_delivery"].clone()
}

fn send(client: &Client, rt: &mut Runtime<Desk>) -> (u64, u32) {
    let _ = client.take_outbound();
    press_host_button(rt, "phone-compose-send");
    let pending = observation(rt);
    let id = pending["pending_id"].as_u64().unwrap();
    assert!(pending["last_result"].is_null());
    let frames = crate::wire_fixture::outbound(client);
    let request = crate::wire_fixture::request(&frames, |command| {
        matches!(command, Command::ApplyInput { .. })
    })
    .unwrap();
    (id, request)
}

fn receipt(client: &Client, rt: &mut Runtime<Desk>, request_id: u32, result: CommandResult) {
    client
        .feed(FrameKind::CommandResult { request_id, result })
        .unwrap();
    rt.update(|d, tx| {
        d.poll(0.0, tx);
    });
    settle_ticks(rt);
}

fn expected(
    id: u64,
    outcome: &str,
    same_text: bool,
    composing: bool,
    code: Option<u16>,
    ready_before_submit: bool,
) -> Value {
    json!({
        "pending_id": null,
        "last_result": {
            "delivery_id": id, "outcome": outcome, "same_text": same_text,
            "composing": composing, "cleared": outcome == "delivered" && same_text && !composing,
            "code": code, "ready_before_submit": ready_before_submit,
        },
    })
}

#[test]
fn composer_observation_binds_real_wire_outcomes_without_payload_or_error_text() {
    for (outcome, result) in [
        ("delivered", CommandResult::Ok),
        (
            "refused",
            CommandResult::Error {
                code: ErrorCode::InvalidCommand,
                message: "PRIVATE-ERROR-SENTINEL".into(),
            },
        ),
        (
            "refused",
            CommandResult::Error {
                code: ErrorCode::UnsafePaste,
                message: "PRIVATE-ERROR-SENTINEL".into(),
            },
        ),
        (
            "unknown",
            CommandResult::Error {
                code: ErrorCode::InputDeliveryUnknown,
                message: "PRIVATE-ERROR-SENTINEL".into(),
            },
        ),
        (
            "unknown",
            CommandResult::Error {
                code: ErrorCode::Unknown(60_000),
                message: "PRIVATE-ERROR-SENTINEL".into(),
            },
        ),
        (
            "unknown",
            CommandResult::Error {
                code: ErrorCode::Unknown(0),
                message: "PRIVATE-ERROR-SENTINEL".into(),
            },
        ),
    ] {
        let (client, mut rt) = phone((393.0, 480.0), false);
        let mut bridge = Bridge::default();
        assert!(
            observation(&rt).is_null(),
            "no active owner is unavailable evidence"
        );
        press_host_button(&mut rt, "phone-compose");
        write(&mut bridge, &mut rt, SECRET);
        let focused = bridge.snapshot(&rt).wanted;
        let (id, request) = send(&client, &mut rt);
        let code = match &result {
            CommandResult::Error { code, .. } => Some(code.as_wire()),
            _ => None,
        };
        receipt(&client, &mut rt, request, result);
        assert_eq!(
            observation(&rt),
            expected(id, outcome, true, false, code, true)
        );
        let state = bridge.snapshot(&rt);
        assert_eq!(state.text, if outcome == "delivered" { "" } else { SECRET });
        assert_eq!(state.wanted, focused, "settlement preserves editor focus");
        let serialized = observation(&rt).to_string();
        assert!(!serialized.contains(SECRET));
        assert!(!serialized.contains("PRIVATE-ERROR-SENTINEL"));
    }
}

fn no_submission(client: &Client) {
    assert!(
        !crate::wire_fixture::outbound(client)
            .iter()
            .any(|frame| matches!(
                frame,
                FrameKind::Command {
                    command: Command::ApplyInput { .. },
                    ..
                } | FrameKind::InputKey { .. }
                    | FrameKind::InputPaste { .. }
            )),
        "queueing, refusing and recovering must not replay the draft"
    );
}

#[test]
fn queued_send_observes_readiness_loss_and_keeps_the_refusal_after_recovery() {
    use phux_protocol::caps::BootstrapStreamProfile;
    use phux_protocol::ids::{BootstrapId, StreamId};
    use phux_protocol::wire::frame::TombstoneReason;

    let (client, mut rt) = phone((393.0, 480.0), false);
    let mut bridge = Bridge::default();
    press_host_button(&mut rt, "phone-compose");
    write(&mut bridge, &mut rt, SECRET);
    let owner = rt.state.active_composer().unwrap().clone();
    let terminal = owner.terminal().clone();
    let epoch = client.connection_epoch();
    let published = client.acquire(&terminal).unwrap();
    let _ = client.take_outbound();
    assert_eq!(crate::mobile::report(&rt, 1, "")["input_ready"], true);
    assert!(client.input_ready(&terminal));
    assert!(
        crate::mobile::controls(&rt)
            .as_array()
            .unwrap()
            .iter()
            .any(|control| control["id"] == "phone-compose-send" && control["enabled"] == true)
    );
    // Queue acceptance is deliberately separated from the next-frame handler.
    assert!(crate::mobile::press(&mut rt, "phone-compose-send"));
    assert!(observation(&rt)["pending_id"].is_null());
    no_submission(&client);
    client
        .feed(FrameKind::BootstrapTombstone {
            terminal_id: terminal.clone(),
            stream_id: StreamId::new(published.stream_id).unwrap(),
            bootstrap_id: BootstrapId::new(published.bootstrap_id).unwrap(),
            reason: TombstoneReason::Resize,
            last_valid_seq: published.last_seq,
        })
        .unwrap();
    assert!(!client.input_ready(&terminal));
    assert_eq!(client.connection_epoch(), epoch);
    assert_eq!(rt.state.active_composer(), Some(&owner));
    settle_ticks(&mut rt);
    let id = observation(&rt)["pending_id"].as_u64().unwrap();
    rt.update(|d, tx| {
        d.poll(0.0, tx);
    });
    settle_ticks(&mut rt);
    let refused = expected(
        id,
        "refused",
        true,
        false,
        Some(ErrorCode::InvalidCommand.as_wire()),
        false,
    );
    assert_eq!(observation(&rt), refused);
    assert_eq!(bridge.snapshot(&rt).text, SECRET);
    no_submission(&client);

    let [begin, chunk, ready] = crate::wire_fixture::bootstrap_frames(
        &terminal,
        [published.stream_id, published.bootstrap_id + 1],
        BootstrapStreamProfile::SynthesizedVtRaw,
        [published.cols, published.rows],
        b"restored",
    );
    client.feed(begin).unwrap();
    client.feed(chunk).unwrap();
    assert!(!client.input_ready(&terminal), "staging is not publication");
    assert_eq!(observation(&rt), refused);
    client.feed(ready).unwrap();
    for _ in 0..2 {
        rt.update(|d, tx| {
            d.poll(0.0, tx);
        });
        settle_ticks(&mut rt);
        assert!(client.input_ready(&terminal));
        assert_eq!(client.connection_epoch(), epoch);
        assert_eq!(rt.state.active_composer(), Some(&owner));
        assert_eq!(bridge.snapshot(&rt).text, SECRET);
        assert_eq!(observation(&rt), refused);
        no_submission(&client);
    }
}

#[test]
fn composer_observation_keeps_the_settlement_decision_after_later_edits() {
    let (client, mut rt) = phone((393.0, 480.0), false);
    let mut bridge = Bridge::default();
    press_host_button(&mut rt, "phone-compose");
    write(&mut bridge, &mut rt, SECRET);
    let (id, request) = send(&client, &mut rt);
    receipt(&client, &mut rt, request, CommandResult::Ok);
    write(&mut bridge, &mut rt, "A later draft");
    assert_eq!(
        observation(&rt),
        expected(id, "delivered", true, false, None, true)
    );
    assert_eq!(bridge.snapshot(&rt).text, "A later draft");
    assert_eq!(
        crate::mobile::report(&rt, 1, "")["composer"]["draft_empty"],
        false
    );
}

#[test]
fn composer_observation_distinguishes_new_text_and_in_progress_composition() {
    for composing in [false, true] {
        let (client, mut rt) = phone((393.0, 480.0), false);
        let mut bridge = Bridge::default();
        press_host_button(&mut rt, "phone-compose");
        write(&mut bridge, &mut rt, SECRET);
        let (id, request) = send(&client, &mut rt);
        if composing {
            let before = bridge.snapshot(&rt);
            assert!(
                bridge
                    .apply(
                        &mut rt,
                        Operation {
                            token: before.token,
                            revision: before.revision,
                            action: Action::Preedit {
                                text: "new".into(),
                                anchor: 0,
                                focus: 3
                            },
                        }
                    )
                    .unwrap()
            );
        } else {
            write(&mut bridge, &mut rt, "A newer draft");
        }
        receipt(&client, &mut rt, request, CommandResult::Ok);
        assert_eq!(
            observation(&rt),
            expected(id, "delivered", composing, composing, None, true)
        );
        assert!(
            !bridge.snapshot(&rt).text.is_empty(),
            "do not erase protected edits"
        );
    }
}

#[test]
fn unmatched_duplicate_and_retired_namespace_receipts_do_not_invent_observations() {
    use phux_client_runtime::control::Event;
    let (client, mut rt) = phone((393.0, 480.0), false);
    let mut bridge = Bridge::default();
    press_host_button(&mut rt, "phone-compose");
    write(&mut bridge, &mut rt, SECRET);
    let (id, request) = send(&client, &mut rt);
    let event = |delivery_id| Event::InputDelivery {
        delivery_id,
        outcome: DeliveryOutcome::Refused,
        code: Some(60_000),
        message: "PRIVATE-ERROR-SENTINEL".into(),
    };
    let before = observation(&rt);
    rt.update(|d, _| assert!(!d.apply_connection(&client, event(id + 1))));
    assert_eq!(observation(&rt), before);
    receipt(&client, &mut rt, request, CommandResult::Ok);
    let settled = observation(&rt);
    rt.update(|d, _| assert!(!d.apply_connection(&client, event(id))));
    assert_eq!(observation(&rt), settled);
    write(&mut bridge, &mut rt, SECRET);
    let (next, _) = send(&client, &mut rt);
    let owner = rt.state.composer_owner().unwrap();
    rt.update(|d, _| d.replace_connection(crate::desk::link::Replacement::Retry));
    rt.update(|d, _| assert!(!d.apply_connection(&client, event(next))));
    assert!(rt.state.composer_draft(&owner).unwrap().delivery.is_none());
    assert_eq!(
        rt.state
            .composer_draft(&owner)
            .unwrap()
            .sending
            .as_ref()
            .unwrap()
            .id,
        next
    );
    assert!(
        observation(&rt).is_null(),
        "retired owner is not active evidence"
    );
}

#[test]
fn only_an_actual_new_submission_resets_the_previous_observation() {
    let (client, mut rt) = phone((393.0, 480.0), false);
    let mut bridge = Bridge::default();
    press_host_button(&mut rt, "phone-compose");
    write(&mut bridge, &mut rt, SECRET);
    let (id, request) = send(&client, &mut rt);
    receipt(&client, &mut rt, request, CommandResult::Ok);
    let previous = observation(&rt);
    let owner = rt.state.composer_owner().unwrap();
    rt.update(|d, _| d.submit_composer(&owner, false)); // Empty: not a submission.
    assert_eq!(observation(&rt), previous);
    write(&mut bridge, &mut rt, "Another draft");
    rt.update(|d, _| {
        let saved = d.connection.client.take();
        d.submit_composer(&owner, false); // Failed enqueue must retain the facts.
        d.connection.client = saved;
    });
    assert_eq!(observation(&rt), previous);
    settle_ticks(&mut rt);
    let (next, _) = send(&client, &mut rt);
    assert_ne!(next, id);
    assert_eq!(
        observation(&rt),
        json!({"pending_id": next, "last_result": null})
    );
}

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

fn expected(id: u64, outcome: &str, same_text: bool, composing: bool) -> Value {
    json!({
        "pending_id": null,
        "last_result": {
            "delivery_id": id, "outcome": outcome, "same_text": same_text,
            "composing": composing, "cleared": outcome == "delivered" && same_text && !composing,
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
            "unknown",
            CommandResult::Error {
                code: ErrorCode::InputDeliveryUnknown,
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
        receipt(&client, &mut rt, request, result);
        assert_eq!(observation(&rt), expected(id, outcome, true, false));
        let state = bridge.snapshot(&rt);
        assert_eq!(state.text, if outcome == "delivered" { "" } else { SECRET });
        assert_eq!(state.wanted, focused, "settlement preserves editor focus");
        let serialized = observation(&rt).to_string();
        assert!(!serialized.contains(SECRET));
        assert!(!serialized.contains("PRIVATE-ERROR-SENTINEL"));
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
    assert_eq!(observation(&rt), expected(id, "delivered", true, false));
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
            expected(id, "delivered", composing, composing)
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
        outcome: DeliveryOutcome::Delivered,
        code: None,
        message: String::new(),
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
            .0,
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

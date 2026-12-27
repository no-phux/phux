//! Real wire receipts distinguish a guarded clear from an ambiguous execution.
use super::*;
use phux_protocol::ids::ResourceId;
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

/// A phone draft, its Send pressed but not yet run (queue acceptance is
/// deliberately separated from the next-frame handler), and its terminal.
fn pressed_send(rt: &mut Runtime<Desk>, client: &Client) -> (Bridge, ResourceId) {
    let mut bridge = Bridge::default();
    press_host_button(rt, "phone-compose");
    write(&mut bridge, rt, SECRET);
    let terminal = rt
        .state
        .active_composer()
        .unwrap()
        .terminal()
        .unwrap()
        .clone();
    let _ = client.take_outbound();
    assert!(client.input_ready(&terminal));
    assert!(crate::mobile::press(rt, "phone-compose-send"));
    assert!(observation(rt)["pending_id"].is_null());
    no_submission(client);
    (bridge, terminal)
}

fn submissions(client: &Client) -> Vec<u32> {
    crate::wire_fixture::outbound(client)
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::ApplyInput { .. },
            } => Some(*request_id),
            _ => None,
        })
        .collect()
}

#[test]
fn queued_send_during_redial_or_before_a_new_epoch_is_observed_keeps_the_draft() {
    for redial in [true, false] {
        let (client, mut rt) = phone((393.0, 480.0), false);
        let (mut bridge, _) = pressed_send(&mut rt, &client);
        if redial {
            client.with_control(|control| control.connection_lost(None));
        } else {
            rt.state.connection.view_epoch = client.connection_epoch() - 1;
        }
        settle_ticks(&mut rt);
        no_submission(&client);
        assert_eq!(
            observation(&rt),
            json!({"pending_id":null,"last_result":null})
        );
        assert_eq!(bridge.snapshot(&rt).text, SECRET);
    }
}

#[test]
fn a_fenced_retry_preserves_the_unknown_receipt_and_draft() {
    let (client, mut rt) = phone((393.0, 480.0), false);
    let mut bridge = Bridge::default();
    press_host_button(&mut rt, "phone-compose");
    write(&mut bridge, &mut rt, SECRET);
    let (id, request) = send(&client, &mut rt);
    let code = ErrorCode::InputDeliveryUnknown;
    receipt(
        &client,
        &mut rt,
        request,
        CommandResult::Error {
            code,
            message: "uncertain input".into(),
        },
    );
    let settled = expected(id, "unknown", true, false, Some(code.as_wire()), true);
    assert_eq!(observation(&rt), settled);
    assert!(client.delivery_fenced(rt.state.active_composer().unwrap().terminal().unwrap()));
    press_host_button(&mut rt, "phone-compose-send");
    no_submission(&client);
    assert_eq!(observation(&rt), settled);
    assert_eq!(bridge.snapshot(&rt).text, SECRET);
}

/// A resize (the keyboard rising) replaces the terminal's generation just
/// as Send runs. The line waits out the swap on the live attach and goes
/// exactly once; it is not refused as if the link were down.
#[test]
fn queued_send_across_a_resize_replacement_goes_once() {
    use phux_protocol::caps::BootstrapStreamProfile;
    use phux_protocol::ids::{BootstrapId, StreamId};
    use phux_protocol::wire::frame::TombstoneReason;

    let (client, mut rt) = phone((393.0, 480.0), false);
    let epoch = client.connection_epoch();
    let (mut bridge, terminal) = pressed_send(&mut rt, &client);
    let published = client.acquire(&terminal).unwrap();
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
    assert!(client.input_waits(&terminal));
    settle_ticks(&mut rt);
    let id = observation(&rt)["pending_id"].as_u64().unwrap();
    let mut sent = submissions(&client);

    let [begin, chunk, ready] = crate::wire_fixture::bootstrap_frames(
        &terminal,
        [published.stream_id, published.bootstrap_id + 1],
        BootstrapStreamProfile::SynthesizedVtRaw,
        [published.cols, published.rows],
        b"restored",
    );
    for frame in [begin, chunk, ready] {
        client.feed(frame).unwrap();
    }
    for _ in 0..2 {
        rt.update(|d, tx| {
            d.poll(0.0, tx);
        });
        settle_ticks(&mut rt);
        sent.extend(submissions(&client));
    }
    assert!(client.input_ready(&terminal));
    assert_eq!(client.connection_epoch(), epoch);
    let [request] = sent[..] else {
        panic!("the line goes exactly once: {sent:?}");
    };
    receipt(&client, &mut rt, request, CommandResult::Ok);
    assert_eq!(
        observation(&rt),
        expected(id, "delivered", true, false, None, false)
    );
    assert_eq!(bridge.snapshot(&rt).text, "");
    no_submission(&client);
}

/// An attach that ends before Send runs is no wait: the line is refused,
/// the draft kept, and nothing goes out.
#[test]
fn queued_send_after_the_attach_ends_is_refused_and_kept() {
    use phux_protocol::wire::frame::DetachReason;

    let (client, mut rt) = phone((393.0, 480.0), false);
    let (mut bridge, terminal) = pressed_send(&mut rt, &client);
    client
        .feed(FrameKind::Detached {
            reason: Some(DetachReason::AuthorizationRevoked),
            message: String::new(),
        })
        .unwrap();
    assert!(!client.input_ready(&terminal));
    assert!(!client.input_waits(&terminal));
    settle_ticks(&mut rt);
    let id = observation(&rt)["pending_id"].as_u64().unwrap();
    rt.update(|d, tx| {
        d.poll(0.0, tx);
    });
    settle_ticks(&mut rt);
    assert_eq!(
        observation(&rt),
        expected(
            id,
            "refused",
            true,
            false,
            Some(ErrorCode::InvalidCommand.as_wire()),
            false,
        )
    );
    assert_eq!(bridge.snapshot(&rt).text, SECRET);
    no_submission(&client);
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

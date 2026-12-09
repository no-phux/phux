//! An answer goes to a live question, never to a bare shell, and a delivered
//! one withdraws its question so every client's card clears (phux-caxdb.12).
use super::*;
use phux_protocol::wire::frame::RESOURCE_PANE_OCCUPANT_KEY;

/// An inventoried pane on an acknowledged-input server, asking `q1`, with
/// the server's occupant record naming `foreground`.
fn asking(foreground: &str, is_pane_shell: bool) -> ControlPlane {
    let mut plane = opened(
        ControlOptions::default(),
        hello_ok_with(&[ServerFeature::AcknowledgedInput]),
    );
    let read = state_id(&outbound(&mut plane));
    answer_state(&mut plane, read, snapshot());
    let record = format!(r#"{{"foreground":"{foreground}","is_pane_shell":{is_pane_shell}}}"#);
    metadata_changed(
        &mut plane,
        RESOURCE_PANE_OCCUPANT_KEY,
        Some(record.as_bytes()),
    );
    asked_event(&mut plane, "q1");
    let _ = (outbound(&mut plane), plane.take_events());
    plane
}

fn typed(frames: &[FrameKind]) -> Option<u32> {
    frames.iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: Command::ApplyInput { .. },
        } => Some(*request_id),
        _ => None,
    })
}

fn withdrawn(frames: &[FrameKind]) -> Vec<String> {
    frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command:
                    Command::ReportAsked {
                        terminal_id,
                        id,
                        question,
                        ..
                    },
                ..
            } if terminal_id == &terminal() && question.is_empty() => Some(id.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn an_answer_to_a_pane_back_at_its_shell_types_nothing_and_closes_the_question() {
    let mut plane = asking("zsh", true);
    let delivery = plane.apply_answer(&terminal(), "q1", "Yes");
    let frames = outbound(&mut plane);
    assert_eq!(typed(&frames), None, "Yes must never reach the shell");
    assert_eq!(withdrawn(&frames), ["q1"], "the dead question is withdrawn");
    assert!(plane.take_events().iter().any(|event| matches!(event,
        Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Refused, message, .. }
            if *delivery_id == delivery && message.contains("question was closed"))));
}

#[test]
fn a_delivered_answer_withdraws_its_question() {
    let mut plane = asking("bash", false);
    let delivery = plane.apply_answer(&terminal(), "q1", "Yes");
    let frames = outbound(&mut plane);
    let request = typed(&frames).expect("a waiting script is typed the answer");
    assert!(withdrawn(&frames).is_empty(), "not before it is delivered");
    answer(&mut plane, request, CommandResult::Ok);
    assert_eq!(withdrawn(&outbound(&mut plane)), ["q1"]);
    assert!(plane.take_events().iter().any(|event| matches!(event,
        Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Delivered, .. }
            if *delivery_id == delivery)));
}

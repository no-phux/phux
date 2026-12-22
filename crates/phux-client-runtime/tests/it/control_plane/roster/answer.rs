//! An answer goes to a live question, never to a bare shell, and a delivered
//! one withdraws its question so every client's card clears (phux-caxdb.12).
use super::*;
use phux_protocol::wire::frame::RESOURCE_PANE_OCCUPANT_KEY;

/// An inventoried pane on an acknowledged-input server, asking `q1`, with
/// the server's occupant `record`.
fn asking(record: &str) -> ControlPlane {
    let mut plane = opened(
        ControlOptions::default(),
        hello_ok_with(&[ServerFeature::AcknowledgedInput]),
    );
    let read = state_id(&outbound(&mut plane));
    answer_state(&mut plane, read, snapshot());
    metadata_changed(
        &mut plane,
        RESOURCE_PANE_OCCUPANT_KEY,
        Some(record.as_bytes()),
    );
    asked_event(&mut plane, "q1");
    let _ = (outbound(&mut plane), plane.take_events());
    plane
}

pub(super) fn typed(frames: &[FrameKind]) -> Option<u32> {
    frames.iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: Command::ApplyInput { .. },
        } => Some(*request_id),
        _ => None,
    })
}

pub(super) fn withdrawn(frames: &[FrameKind]) -> Vec<String> {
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
fn an_offline_answer_is_refused_instead_of_replayed_on_reconnect() -> Result<(), &'static str> {
    let mut plane = asking(r#"{"foreground":"bash","is_pane_shell":false}"#);
    plane.connection_lost(None);
    let delivery = plane.apply_answer(&terminal(), "q1", "Yes");
    assert!(plane.take_events().iter().any(|event| matches!(event,
        Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Refused, .. }
            if *delivery_id == delivery)));
    reopen(
        &mut plane,
        hello_ok_with(&[ServerFeature::AcknowledgedInput]),
    );
    let frames = outbound(&mut plane);
    assert_eq!(typed(&frames), None);
    answer_state(&mut plane, state_id(&frames), snapshot());
    plane.apply_answer(&terminal(), "q1", "Yes");
    assert_eq!(typed(&outbound(&mut plane)), None);
    asked_event(&mut plane, "q2");
    plane.apply_answer(&terminal(), "q2", "No");
    typed(&outbound(&mut plane)).ok_or("a fresh live question can be answered")?;
    Ok(())
}

#[test]
fn an_interrupted_answer_never_replays_into_a_replacement() -> Result<(), &'static str> {
    for replace_before_loss in [false, true] {
        let mut plane = asking(r#"{"foreground":"bash","is_pane_shell":false}"#);
        let first = plane.apply_answer(&terminal(), "q1", "Yes");
        // Drop the frame before it reaches the server. Dedupe has no record.
        typed(&outbound(&mut plane)).ok_or("missing first attempt")?;
        let later = plane.apply_line(&terminal(), "behind q1");
        let other = plane.apply_line(&ResourceId::local(8), "ordinary");
        let original = only_input(&mut plane)?;
        if replace_before_loss {
            // Discarding the old withdrawal must not restore replay eligibility.
            asked_event(&mut plane, "q2");
        } else {
            plane.connection_lost(None);
        }
        reopen(
            &mut plane,
            hello_ok_with(&[ServerFeature::AcknowledgedInput]),
        );
        let retry = only_input(&mut plane)?;
        assert_ne!(original.0, retry.0);
        assert_eq!(
            original.1, retry.1,
            "preserve the ordinary operation id and payload"
        );
        answer(&mut plane, retry.0, CommandResult::Ok);
        assert_eq!(
            deliveries(&mut plane),
            [
                (first, DeliveryOutcome::Unknown),
                (later, DeliveryOutcome::Refused),
                (other, DeliveryOutcome::Delivered),
            ]
        );
        check_answer_fence(&mut plane, first)?;
    }
    Ok(())
}

fn only_input(plane: &mut ControlPlane) -> Result<(u32, Command), &'static str> {
    let frames = outbound(plane);
    assert!(withdrawn(&frames).is_empty());
    let mut inputs = frames.into_iter().filter_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: command @ Command::ApplyInput { .. },
        } => Some((request_id, command)),
        _ => None,
    });
    let input = inputs.next().ok_or("missing ordinary input")?;
    assert!(inputs.next().is_none(), "unexpected extra input for q1");
    Ok(input)
}

fn deliveries(plane: &mut ControlPlane) -> Vec<(u64, DeliveryOutcome)> {
    plane
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            Event::InputDelivery {
                delivery_id,
                outcome,
                ..
            } => Some((delivery_id, outcome)),
            _ => None,
        })
        .collect()
}

fn check_answer_fence(plane: &mut ControlPlane, first: u64) -> Result<(), &'static str> {
    let old = plane.projection_fence(&terminal()).ok_or("missing fence")?;
    assert_eq!(old.delivery_id, first);
    asked_event(plane, "q2");
    let blocked = plane.apply_answer(&terminal(), "q2", "No");
    assert_eq!(deliveries(plane), [(blocked, DeliveryOutcome::Refused)]);
    let frames = outbound(plane);
    assert_eq!(typed(&frames), None);
    assert!(withdrawn(&frames).is_empty());

    reopen(plane, hello_ok_with(&[ServerFeature::AcknowledgedInput]));
    assert!(deliveries(plane).is_empty());
    assert!(!plane.acknowledge_projection_if(&terminal(), old));
    let current = plane.projection_fence(&terminal()).ok_or("lost fence")?;
    assert!(plane.acknowledge_projection_if(&terminal(), current));
    asked_event(plane, "q2");
    let fresh = plane.apply_answer(&terminal(), "q2", "No");
    let request = typed(&outbound(plane)).ok_or("fresh answer blocked")?;
    answer(plane, request, CommandResult::Ok);
    assert_eq!(deliveries(plane), [(fresh, DeliveryOutcome::Delivered)]);
    assert_eq!(withdrawn(&outbound(plane)), ["q2"]);
    Ok(())
}

#[test]
fn manual_lifecycle_fences_answers_without_requesting_recovery() {
    check_manual_gap(journal_gap);
    check_manual_gap(|plane| {
        event(
            plane,
            Some(terminal()),
            AgentEvent::SourceGap { dropped: 1 },
        );
    });
    check_manual_gap(|plane| {
        for _ in 0..phux_client_runtime::control::EVENT_QUEUE_CAP {
            event(plane, Some(terminal()), AgentEvent::Bell);
        }
    });
}

fn check_manual_gap(gap: fn(&mut ControlPlane)) {
    let mut plane = opened(
        ControlOptions {
            automatic_lifecycle: false,
            ..ControlOptions::default()
        },
        hello_ok_with(&[ServerFeature::AcknowledgedInput]),
    );
    let _ = outbound(&mut plane);
    asked_event(&mut plane, "q1");
    gap(&mut plane);
    assert!(outbound(&mut plane).is_empty(), "unexpected recovery read");
    let _ = plane.take_events();
    let refused = plane.apply_answer(&terminal(), "q1", "Yes");
    assert!(outbound(&mut plane).is_empty(), "stale answer was sent");
    assert!(plane.take_events().iter().any(|event| matches!(event,
        Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Refused, .. }
            if *delivery_id == refused)));

    asked_event(&mut plane, "q1");
    plane.apply_answer(&terminal(), "q1", "No");
    assert!(typed(&outbound(&mut plane)).is_some());
}

#[test]
fn a_title_question_needs_fresh_evidence_after_a_gap_or_reconnect() -> Result<(), &'static str> {
    let hello = || hello_ok_with(&[ServerFeature::AcknowledgedInput]);
    for reconnect in [false, true] {
        let mut plane = opened(ControlOptions::default(), hello());
        let _ = answer_queued_state(&mut plane, with_second_pane());
        title_changed(&mut plane, "phux-ask[q1]:Proceed?");
        event(
            &mut plane,
            Some(ResourceId::local(8)),
            AgentEvent::TitleChanged {
                title: "opencode".into(),
            },
        );
        if reconnect {
            plane.connection_lost(None);
            reopen(&mut plane, hello());
        } else {
            journal_gap(&mut plane);
        }
        let read = state_id(&outbound(&mut plane));
        refuse_old_title(&mut plane)?;
        answer_state(&mut plane, read, with_second_pane());
        refuse_old_title(&mut plane)?;
        let fresh = "phux-ask[q1]:Deploy?";
        title_changed(&mut plane, fresh);
        let topology = plane.topology().ok_or("missing topology")?;
        assert_eq!(topology.panes[0].title.as_deref(), Some(fresh));
        plane.apply_answer(&terminal(), "q1", "No");
        typed(&outbound(&mut plane)).ok_or("fresh live title was ignored")?;
    }
    Ok(())
}

fn refuse_old_title(plane: &mut ControlPlane) -> Result<(), &'static str> {
    let refused = plane.apply_answer(&terminal(), "q1", "Yes");
    let frames = outbound(plane);
    assert_eq!(typed(&frames), None);
    assert!(withdrawn(&frames).is_empty());
    assert!(plane.take_events().iter().any(|event| matches!(event,
        Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Refused, .. }
            if *delivery_id == refused)));
    let topology = plane.topology().ok_or("missing topology")?;
    assert_eq!(topology.panes[0].title, None);
    assert_eq!(topology.resources[0].title, None);
    assert_eq!(topology.panes[1].title.as_deref(), Some("opencode"));
    assert_eq!(topology.resources[1].title.as_deref(), Some("opencode"));
    Ok(())
}

#[test]
fn the_new_attach_keeps_its_own_question_title() -> Result<(), &'static str> {
    let (mut plane, attach_id) = negotiated();
    let mut current = snapshot();
    let title = "phux-ask[q2]:Continue?";
    current.resources[0].program_title = Some(title.into());
    plane.attached(attach_id, current);
    let topology = plane.topology().ok_or("missing topology")?;
    assert_eq!(topology.panes[0].title.as_deref(), Some(title));
    assert_eq!(topology.resources[0].title.as_deref(), Some(title));
    Ok(())
}

#[test]
fn an_answer_never_waits_behind_input_to_the_same_pane() -> Result<(), &'static str> {
    let mut plane = asking(r#"{"foreground":"bash","is_pane_shell":false}"#);
    let prior = plane.apply_line(&terminal(), "earlier");
    let request = typed(&outbound(&mut plane)).ok_or("missing prior input")?;
    let refused = plane.apply_answer(&terminal(), "q1", "Yes");
    let frames = outbound(&mut plane);
    assert_eq!(typed(&frames), None);
    assert!(withdrawn(&frames).is_empty());
    let receipts = plane.take_events();

    let other = ResourceId::local(8);
    event(
        &mut plane,
        Some(other.clone()),
        AgentEvent::Asked {
            id: "other".into(),
            question: "Continue?".into(),
            suggestions: vec![],
            elapsed_seconds: None,
            resource: None,
        },
    );
    plane.apply_answer(&other, "other", "Yes");
    assert!(outbound(&mut plane).iter().any(|frame| matches!(frame,
        FrameKind::Command { command: Command::ApplyInput { terminal_id, .. }, .. }
            if terminal_id == &other)));

    asked_event(&mut plane, "q2");
    answer(&mut plane, request, CommandResult::Ok);
    let frames = outbound(&mut plane);
    assert_eq!(typed(&frames), None, "q1 must not be typed into q2");
    assert!(withdrawn(&frames).is_empty());
    assert!(receipts.iter().any(|event| matches!(event,
        Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Refused, .. }
            if *delivery_id == refused)));
    assert!(plane.take_events().iter().any(|event| matches!(event,
        Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Delivered, .. }
            if *delivery_id == prior)));
    plane.apply_answer(&terminal(), "q2", "No");
    typed(&outbound(&mut plane)).ok_or("the idle pane must accept q2")?;
    Ok(())
}

#[test]
fn an_answer_to_a_pane_back_at_its_shell_types_nothing_and_closes_the_question() {
    let mut plane = asking(r#"{"foreground":"zsh","is_pane_shell":true}"#);
    let delivery = plane.apply_answer(&terminal(), "q1", "Yes");
    let frames = outbound(&mut plane);
    assert_eq!(typed(&frames), None, "Yes must never reach the shell");
    assert_eq!(withdrawn(&frames), ["q1"], "the dead question is withdrawn");
    assert!(plane.take_events().iter().any(|event| matches!(event,
        Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Refused, message, .. }
            if *delivery_id == delivery && message.contains("question was closed"))));
}

#[test]
fn a_late_delivery_withdraws_only_the_original_question() -> Result<(), &'static str> {
    for (clear, prompt, expected) in [
        (false, "Proceed?", vec!["q1"]),
        (false, "Deploy?", vec![]),
        (true, "Proceed?", vec![]),
    ] {
        let mut plane = asking(r#"{"foreground":"bash","is_pane_shell":false}"#);
        let delivery = plane.apply_answer(&terminal(), "q1", "Yes");
        let request = typed(&outbound(&mut plane)).ok_or("missing answer")?;
        if clear {
            asked_changed(&mut plane, None);
        }
        event(
            &mut plane,
            Some(terminal()),
            AgentEvent::Asked {
                id: "q1".into(),
                question: prompt.into(),
                suggestions: vec![],
                elapsed_seconds: Some(10),
                resource: None,
            },
        );
        answer(&mut plane, request, CommandResult::Ok);
        assert_eq!(withdrawn(&outbound(&mut plane)), expected);
        assert!(plane.take_events().iter().any(|event| matches!(event,
            Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Delivered, .. }
                if *delivery_id == delivery)));
    }
    Ok(())
}

#[test]
fn a_delivered_answer_withdraws_its_question() {
    let mut plane = asking(r#"{"foreground":"bash","is_pane_shell":false}"#);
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

/// `phux ask … && read x`: the pane's own shell holds the foreground while
/// it reads the answer, in line mode. That asker is still here.
#[test]
fn an_answer_reaches_a_shell_that_reads_it_as_a_line() -> Result<(), String> {
    let mut plane = asking(r#"{"foreground":"zsh","is_pane_shell":true,"line_mode":true}"#);
    plane.apply_answer(&terminal(), "q1", "Yes");
    let frames = outbound(&mut plane);
    typed(&frames).ok_or("the waiting shell is typed the answer")?;
    if !withdrawn(&frames).is_empty() {
        return Err("the live question is not withdrawn".to_owned());
    }
    Ok(())
}

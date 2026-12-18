//! The server-owned `phux.agent.asked/v1` flag: subscribe, read, fence, retract.
use super::*;

fn question_read(plane: &mut ControlPlane) -> Option<u32> {
    outbound(plane).into_iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: Command::NativeAgent { .. },
        } => Some(request_id),
        _ => None,
    })
}

fn question_reply(id: &str) -> Result<CommandResult, Box<dyn std::error::Error>> {
    use phux_protocol::ids::{AuthorityId, ResourceKey};
    use phux_protocol::native_agent::questions::{
        CurrentQuestion, CurrentQuestions, PtyQuestionSource, QuestionContext,
    };
    let current = CurrentQuestions {
        schema_version: 1,
        authority: AuthorityId::new([1; 16]).ok_or("authority")?,
        resource: ResourceKey::new([2; 16]).ok_or("resource")?,
        context: QuestionContext::Pty,
        questions: vec![CurrentQuestion::PtyEvidence {
            source: PtyQuestionSource::Hook,
            id: id.into(),
            question: "Proceed?".into(),
            suggestions: Vec::new(),
        }],
    };
    Ok(CommandResult::OkWith(CommandValue::Json(
        serde_json::to_string(&current)?,
    )))
}

fn reading_question() -> Result<(ControlPlane, u32), &'static str> {
    let hello = server_hello()
        .features(ServerFeatureSet::with(&[ServerFeature::AcknowledgedInput]))
        .features_ext(ServerFeatureExtSet::with(&[
            ServerFeatureExt::CurrentQuestions,
        ]))
        .build();
    let mut plane = opened(ControlOptions::default(), hello);
    let asked = asked_id(&answer_queued_state(&mut plane, snapshot()));
    answer_metadata(&mut plane, asked, Some(b"1"));
    let first = question_read(&mut plane).ok_or("first question read")?;
    Ok((plane, first))
}

fn question_ids(plane: &mut ControlPlane) -> Vec<String> {
    plane
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            Event::AgentAsked { question_id, .. } => Some(question_id),
            _ => None,
        })
        .collect()
}

#[test]
fn a_held_answer_waits_for_confirmation_after_a_gap() -> Result<(), Box<dyn std::error::Error>> {
    for (current, announced) in [("q1", vec![]), ("q2", vec!["q2"])] {
        let (mut plane, first) = reading_question()?;
        plane.reply(first, question_reply("q1")?);
        assert_eq!(question_ids(&mut plane), ["q1"]);
        journal_gap(&mut plane);
        let delivery = plane.apply_answer(&terminal(), "q1", "Yes");
        let frames = outbound(&mut plane);
        assert_eq!(answer::typed(&frames), None);
        assert!(answer::withdrawn(&frames).is_empty());
        assert!(plane.take_events().iter().any(|event| matches!(event,
            Event::InputDelivery { delivery_id, outcome: DeliveryOutcome::Refused, .. }
                if *delivery_id == delivery)));

        answer_state(&mut plane, state_id(&frames), snapshot());
        let asked = asked_id(&outbound(&mut plane));
        answer_metadata(&mut plane, asked, Some(b"1"));
        let fresh = question_read(&mut plane).ok_or("post-gap question read")?;
        plane.reply(fresh, question_reply(current)?);
        assert_eq!(question_ids(&mut plane), announced);
        plane.apply_answer(&terminal(), current, "Yes");
        assert!(answer::typed(&outbound(&mut plane)).is_some());
    }
    Ok(())
}

#[test]
fn a_journal_gap_replaces_the_question_read_even_if_the_old_reply_arrives_last()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut plane, old) = reading_question()?;
    journal_gap(&mut plane);
    let asked = asked_id(&answer_queued_state(&mut plane, snapshot()));
    answer_metadata(&mut plane, asked, Some(b"1"));
    let fresh = question_read(&mut plane).ok_or("post-gap question read")?;
    assert_ne!(old, fresh);
    plane.reply(fresh, question_reply("new")?);
    plane.reply(old, question_reply("old")?);
    assert_eq!(question_ids(&mut plane), ["new"]);
    Ok(())
}

#[test]
fn late_question_replies_cannot_replace_live_asks_or_revive_cleared_ones()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut plane, first) = reading_question()?;
    asked_event(&mut plane, "live");
    plane.reply(first, question_reply("stale")?);

    asked_changed(&mut plane, None);
    asked_changed(&mut plane, Some(b"1"));
    let second = question_read(&mut plane).ok_or("second question read")?;
    asked_changed(&mut plane, None);
    asked_changed(&mut plane, Some(b"1"));
    let third = question_read(&mut plane).ok_or("replacement question read")?;
    plane.reply(second, question_reply("cleared")?);
    plane.reply(third, question_reply("current")?);

    asked_changed(&mut plane, None);
    asked_changed(&mut plane, Some(b"1"));
    let last = question_read(&mut plane).ok_or("last question read")?;
    event(
        &mut plane,
        Some(terminal()),
        AgentEvent::ResourceClosed { exit_status: None },
    );
    plane.reply(last, question_reply("closed")?);

    assert_eq!(question_ids(&mut plane), ["live", "current"]);
    Ok(())
}

#[test]
fn the_asked_flag_is_subscribed_before_it_is_read_and_reports_the_level() {
    let (mut plane, agent, asked) = discovered_both();
    assert_ne!(agent, asked);
    // Any present value reads as asked, not only `1`.
    answer_metadata(&mut plane, asked, Some(b"yes"));
    assert_eq!(asked_levels(&mut plane), vec![true]);
    let (mut plane, _, asked) = discovered_both();
    answer_metadata(&mut plane, asked, None);
    assert_eq!(asked_levels(&mut plane), vec![false]);
}

#[test]
fn a_live_clear_retracts_the_question_and_fences_the_delayed_read() {
    let (mut plane, _, asked) = discovered_both();
    asked_changed(&mut plane, Some(b"1"));
    asked_event(&mut plane, "q1");
    asked_changed(&mut plane, None);
    // The read was issued before both changes: its `1` must not resurrect
    // the retracted question.
    answer_metadata(&mut plane, asked, Some(b"1"));
    let events = plane.take_events();
    let order: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::AgentAskedState { asked, .. } => Some(format!("level {asked}")),
            Event::AgentAsked { question_id, .. } => Some(format!("asked {question_id}")),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["level true", "asked q1", "level false"]);
    // Raw consumers still see the live frames.
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, Event::Frame(frame) if matches!(&**frame, FrameKind::MetadataChanged { key, .. } if key == RESOURCE_ASKED_KEY)))
            .count(),
        2
    );
}

#[test]
fn a_closed_terminal_publishes_no_late_asked_level() {
    let (mut plane, _, asked) = discovered_both();
    event(
        &mut plane,
        Some(terminal()),
        AgentEvent::ResourceClosed { exit_status: None },
    );
    answer_metadata(&mut plane, asked, Some(b"1"));
    assert!(asked_levels(&mut plane).is_empty());
}

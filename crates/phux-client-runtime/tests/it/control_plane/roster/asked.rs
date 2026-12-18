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

#[test]
fn late_question_replies_cannot_replace_live_asks_or_revive_cleared_ones()
-> Result<(), Box<dyn std::error::Error>> {
    let hello = hello_ok_ext(&[ServerFeatureExt::CurrentQuestions]);
    let mut plane = opened(ControlOptions::default(), hello);
    let state = state_id(&outbound(&mut plane));
    answer_state(&mut plane, state, snapshot());
    let asked = asked_id(&outbound(&mut plane));
    answer_metadata(&mut plane, asked, Some(b"1"));
    let first = question_read(&mut plane).ok_or("first question read")?;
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

    let ids: Vec<_> = plane
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            Event::AgentAsked { question_id, .. } => Some(question_id),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["live", "current"]);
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

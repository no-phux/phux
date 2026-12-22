use super::*;
use crate::control::{AgentEvent, ControlError, ControlOptions, DeliveryOutcome};
use phux_client_core::input_replay::validate_apply_input_batch;
use phux_protocol::wire::DecodeError;
use phux_protocol::wire::decode::Decoder;
use phux_protocol::wire::frame::Command;

/// A sender's batch builder.
type Batch = fn(&str) -> Vec<InputEvent>;
/// A sender under test.
type Send = fn(&mut ControlPlane, &ResourceId, &str) -> u64;

/// Each local apply batch, by its overhead, built by the senders' own
/// builders. Every local terminal id encodes in the same 5 bytes.
fn apply_batches() -> [(&'static str, usize, Batch); 4] {
    [
        ("apply_line", APPLY_LINE_OVERHEAD, |text| {
            paste_then_key(text, PasteTrust::Trusted, PhysicalKey::Enter)
        }),
        ("apply_tab_completion", APPLY_LINE_OVERHEAD, |text| {
            paste_then_key(text, PasteTrust::Untrusted, PhysicalKey::Tab)
        }),
        ("apply_paste", APPLY_PASTE_OVERHEAD, |text| {
            paste(text, PasteTrust::Untrusted)
        }),
        ("apply_user_paste", APPLY_PASTE_OVERHEAD, |text| {
            paste(text, PasteTrust::Trusted)
        }),
    ]
}

fn apply_frame(events: Vec<InputEvent>) -> Vec<u8> {
    crate::control::encode(&FrameKind::Command {
        request_id: u32::MAX,
        command: Command::ApplyInput {
            operation_id: mint_input_operation_id(),
            terminal_id: ResourceId::local(u32::MAX),
            events,
            quiet_ms: None,
        },
    })
}

/// The `COMMAND` field (id 2) the server measures against the cap.
fn command_body_len(frame: &[u8]) -> usize {
    let mut dec = Decoder::new(&frame[5..]);
    while let Some((id, value)) = dec.read_field().expect("well-formed frame") {
        if id == 2 {
            return value.len();
        }
    }
    panic!("COMMAND without a command field");
}

/// Text exactly `MAX - OVERHEAD` long encodes to exactly the cap through
/// the real encoder and decodes; one byte more is what the server refuses.
#[test]
fn apply_overheads_are_exact_encoded_command_overheads() {
    for (name, overhead, batch) in apply_batches() {
        let text = "x".repeat(MAX_APPLY_INPUT_COMMAND_BODY - overhead);
        let at_cap = apply_frame(batch(&text));
        assert_eq!(
            command_body_len(&at_cap),
            MAX_APPLY_INPUT_COMMAND_BODY,
            "{name}"
        );
        assert!(FrameKind::decode(&at_cap).is_ok(), "{name} at the cap");

        let over = apply_frame(batch(&format!("{text}x")));
        assert_eq!(
            FrameKind::decode(&over).unwrap_err(),
            DecodeError::ApplyInputLimitExceeded,
            "{name} one byte over"
        );
    }
}

/// The journal's conservative batch rule still bounds the real encoding
/// now each event carries a `u32` record length: the largest batch it
/// admits of each fixed-width event, behind a 255-byte satellite host,
/// encodes within the cap.
#[test]
fn the_batch_rule_bounds_the_length_prefixed_encoding() {
    use phux_protocol::input::key::{KeyAction, ModSet};
    use phux_protocol::input::mouse::{MouseAction, MouseButton};
    use phux_protocol::wire::frame::MAX_APPLY_INPUT_EVENTS;

    let mouse = InputEvent::Mouse(MouseEvent {
        action: MouseAction::Press,
        button: MouseButton::Left,
        mods: ModSet::empty(),
        x: 1.0,
        y: 1.0,
    });
    let key = InputEvent::Key(KeyEvent {
        action: KeyAction::Press,
        key: PhysicalKey::A,
        mods: ModSet::empty(),
        consumed_mods: ModSet::empty(),
        composing: false,
        text: Some(String::new()),
        unshifted_codepoint: Some(u32::from('a')),
    });
    let focus = InputEvent::Focus(FocusEvent::Gained);
    let satellite = ResourceId::satellite("h".repeat(255), u32::MAX);
    for widest in [mouse, key, focus] {
        let mut events = vec![widest; MAX_APPLY_INPUT_EVENTS - 1];
        let filler = (0..=MAX_APPLY_INPUT_COMMAND_BODY)
            .rev()
            .find(|len| {
                let mut batch = events.clone();
                batch.extend(paste(&"x".repeat(*len), PasteTrust::Trusted));
                validate_apply_input_batch(&batch).is_ok()
            })
            .expect("an empty paste fits");
        events.extend(paste(&"x".repeat(filler), PasteTrust::Trusted));
        let frame = crate::control::encode(&FrameKind::Command {
            request_id: 1,
            command: Command::ApplyInput {
                operation_id: mint_input_operation_id(),
                terminal_id: satellite.clone(),
                events,
                quiet_ms: None,
            },
        });
        assert!(command_body_len(&frame) <= MAX_APPLY_INPUT_COMMAND_BODY);
    }
}

/// One byte over the exact overhead is refused before anything is queued.
#[test]
fn one_byte_over_the_command_cap_is_refused_client_side() {
    let pane = ResourceId::local(7);
    let line = "x".repeat(MAX_APPLY_INPUT_COMMAND_BODY - APPLY_LINE_OVERHEAD + 1);
    let pasted = "x".repeat(MAX_APPLY_INPUT_COMMAND_BODY - APPLY_PASTE_OVERHEAD + 1);
    let sends: [(&str, Send, &str); 3] = [
        ("apply_line", ControlPlane::apply_line, &line),
        (
            "apply_tab_completion",
            ControlPlane::apply_tab_completion,
            &line,
        ),
        ("apply_paste", ControlPlane::apply_paste, &pasted),
    ];
    for (name, send, text) in sends {
        let mut control = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
        send(&mut control, &pane, text);
        let message = refusal(&mut control).unwrap_or_else(|| panic!("{name} refused"));
        assert!(
            message.contains("64 KiB command limit"),
            "{name}: {message}"
        );
        assert!(!control.has_outbound(), "{name} queued nothing");
    }
}

fn refusal(control: &mut ControlPlane) -> Option<String> {
    control
        .take_events()
        .into_iter()
        .find_map(|event| match event {
            Event::InputDelivery {
                outcome: DeliveryOutcome::Refused,
                message,
                ..
            } => Some(message),
            _ => None,
        })
}

fn connected_control() -> Result<ControlPlane, ControlError> {
    use phux_protocol::caps::{ServerFeature, ServerFeatureSet};
    use phux_wire_fixtures::{HelloOk, l3_caps};

    let mut control = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
    control.connection_opened();
    control.take_outbound();
    let hello = HelloOk::new([1; 16], l3_caps())
        .features(ServerFeatureSet::with(&[ServerFeature::AcknowledgedInput]));
    control.feed(hello.build())?;
    control.take_outbound();
    Ok(control)
}

/// The gate `phux agent answer` applies, on the runtime path: no ask,
/// a different ask, and an unsafe answer each type nothing; the ask the
/// event stream announced is answerable even with no title sentinel.
#[test]
fn an_answer_only_types_into_the_question_it_names() -> Result<(), ControlError> {
    let mut control = connected_control()?;
    let pane = ResourceId::local(7);
    control.apply_answer(&pane, "q1", "yes");
    assert!(refusal(&mut control).is_some(), "no live ask must refuse");

    control.fold_agent_event(
        pane.clone(),
        AgentEvent::Asked {
            id: "q1".into(),
            question: "Deploy?".into(),
            suggestions: vec!["yes".into()],
            elapsed_seconds: None,
            resource: None,
        },
    );
    control.take_events();
    control.apply_answer(&pane, "q0", "yes");
    assert!(refusal(&mut control).is_some(), "a stale id must refuse");
    control.apply_answer(&pane, "q1", "yes\nno");
    assert!(refusal(&mut control).is_some(), "a line break must refuse");
    assert!(!control.has_outbound());
    control.apply_answer(&pane, "q1", "yes");
    assert!(
        refusal(&mut control).is_none(),
        "the live ask is answerable"
    );
    assert!(control.has_outbound());
    Ok(())
}

#[test]
fn a_first_answer_can_start_an_inactive_journal() -> Result<(), ControlError> {
    let mut control = connected_control()?;
    control.input_replay.connection_lost();
    let pane = ResourceId::local(7);
    control.fold_agent_event(
        pane.clone(),
        AgentEvent::Asked {
            id: "q1".into(),
            question: "Deploy?".into(),
            suggestions: Vec::new(),
            elapsed_seconds: None,
            resource: None,
        },
    );
    control.apply_answer(&pane, "q1", "yes");
    assert!(control.input_replay.active());
    assert!(control.has_outbound());
    assert!(refusal(&mut control).is_none());
    Ok(())
}

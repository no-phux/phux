use super::*;

// --- agent-detector dirty-flag accounting -------------------

/// `detect_tick` consumes the detector dirty flag only when it scanned; an
/// unidentified pane never scans, so the flag must survive.
#[test]
fn detect_tick_keeps_the_dirty_flag_when_it_performs_no_scan() {
    let bundle = TerminalActor::new(20, 5).expect("new");
    let mut actor = bundle.actor;
    actor.agent_detect = Some(AgentDetector::new(
        crate::agent_detect::rules::global(),
        std::time::Instant::now(),
    ));

    // The agent paints. No agent is identified yet (no PTY, so identity
    // never resolves), so this tick cannot scan.
    actor.vt_write_for_test(b"a permission dialog");
    assert!(actor.agent_dirty_since_detect, "the grid changed");

    assert!(actor.detect_tick().is_some(), "the detector ran");
    assert!(
        actor.agent_dirty_since_detect,
        "a tick that performed no scan must not consume the evidence that a scan is owed",
    );
}

/// Once identified, the scan runs and consumes the flag.
#[test]
fn detect_tick_consumes_the_dirty_flag_when_it_scans() {
    let bundle = TerminalActor::new(20, 5).expect("new");
    let mut actor = bundle.actor;
    let now = std::time::Instant::now();
    let mut detector = AgentDetector::new(crate::agent_detect::rules::global(), now);
    detector.force_identity("claude", now);
    actor.agent_detect = Some(detector);

    actor.vt_write_for_test(b"some output");
    assert!(actor.agent_dirty_since_detect);

    assert!(actor.detect_tick().is_some(), "the detector ran");
    assert!(
        !actor.agent_dirty_since_detect,
        "a scan consumes the flag; otherwise every tick re-projects the grid forever",
    );
}

#[test]
fn input_snapshot_publishes_after_seed_output_and_resize() {
    let seeded = TerminalActor::new_with_seed(80, 24, b"\x1b[?2004h").expect("seeded");
    assert!(
        seeded
            .actor
            .process
            .input_snapshot_tx
            .borrow()
            .bracketed_paste
    );

    let mut actor = seeded.actor;
    let mut snapshots = actor.process.input_snapshot_tx.subscribe();
    snapshots.borrow_and_update();
    actor.vt_write_for_test(b"\x1b[?1004h");
    assert!(snapshots.has_changed().expect("publisher alive"));
    assert!(snapshots.borrow_and_update().focus_reporting);

    actor.handle_resize(101, 39, Some((11, 19)));
    assert!(snapshots.has_changed().expect("publisher alive"));
    let resized = *snapshots.borrow_and_update();
    assert_eq!((resized.cols, resized.rows), (101, 39));
    assert_eq!(resized.cell_px, (11, 19));
}

/// Without a live `AgentSession`, a state record falls back to the
/// detector path: a real report, not a swallowed one.
#[test]
fn a_synthesized_state_record_falls_back_to_the_detector_path() {
    let bundle = TerminalActor::new(20, 5).expect("new");
    let mut actor = bundle.actor;
    let now = std::time::Instant::now();
    let mut detector = AgentDetector::new(crate::agent_detect::rules::global(), now);
    detector.force_identity("claude", now);
    actor.agent_detect = Some(detector);
    actor.agent_dirty_since_detect = false;

    actor
        .synthesize_state_record(crate::agent_detect::DetectedState::Blocked)
        .expect("the fallback accepts the report");

    assert_eq!(
        actor
            .agent_detect
            .as_ref()
            .and_then(AgentDetector::published_state),
        Some(crate::agent_detect::DetectedState::Blocked),
        "the hook's evidence still reaches the record",
    );
    assert!(
        actor.agent_dirty_since_detect,
        "and still forces one ordinary derivation, so it cannot latch",
    );
}

#[test]
fn program_status_bel_terminators_are_not_bells_but_ground_bel_is() {
    let mut actor = TerminalActor::new(20, 5).expect("new").actor;
    let (sink, mut events) = mpsc::channel(8);
    actor.set_event_sink(sink);
    actor.feed_for_test(b"\x1b]7501;state=working");
    actor.feed_for_test(b"\x07\x1b]7501;?\x07\x1b]99;ignored\x07");
    while let Ok(event) = events.try_recv() {
        assert!(
            !matches!(event.event, AgentEvent::Bell),
            "OSC terminators must not ring"
        );
    }
    actor.feed_for_test(b"\x07\x07");
    assert!(matches!(
        events.try_recv().map(|event| event.event),
        Ok(AgentEvent::Bell)
    ));
    assert!(matches!(
        events.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));
}

#[test]
fn osc_9_and_777_ring_the_pane_bell() -> Result<(), String> {
    let mut actor = TerminalActor::new(20, 5).map_err(|e| e.to_string())?.actor;
    let (sink, mut events) = mpsc::channel(8);
    actor.set_event_sink(sink);
    for sequence in [
        &b"\x1b]9;done\x07"[..],
        b"\x1b]777;notify;build;failed\x1b\\",
    ] {
        actor.feed_for_test(sequence);
        let bells = std::iter::from_fn(|| events.try_recv().ok())
            .filter(|event| matches!(event.event, AgentEvent::Bell))
            .count();
        if bells != 1 {
            return Err(format!("{} rang {bells} times", sequence.escape_ascii()));
        }
    }
    // OSC 9;4 is progress, not a notification.
    actor.feed_for_test(b"\x1b]9;4;1;50\x07");
    let progress_rang = std::iter::from_fn(|| events.try_recv().ok())
        .any(|event| matches!(event.event, AgentEvent::Bell));
    if progress_rang {
        return Err("OSC 9;4 rang".to_owned());
    }
    Ok(())
}

/// With no manifest loaded (`PHUX_AGENT_DETECT=0`) the detector still
/// samples the pane, but reported agent state is refused, not parked.
#[test]
fn reported_state_is_refused_when_no_agent_can_be_identified() {
    use phux_agent_session::parent::AgentParentRequest;
    use phux_protocol::wire::frame::ReportedAgentState;

    let bundle = TerminalActor::new(20, 5).expect("new");
    let mut actor = bundle.actor;
    actor.agent_detect = Some(AgentDetector::new(
        std::rc::Rc::new(crate::agent_detect::rules::RuleSet::default()),
        std::time::Instant::now(),
    ));
    let unavailable = Err("agent detection is unavailable for this pane".to_owned());
    assert_eq!(
        actor.apply_hook_state(crate::agent_detect::DetectedState::Working, false),
        unavailable
    );
    let (reply, mut answer) = tokio::sync::oneshot::channel();
    actor.handle_agent_parent_request(AgentParentRequest::ReportStreamState {
        state: Some(ReportedAgentState::Working),
        reply,
    });
    assert_eq!(answer.try_recv().expect("answered"), unavailable);

    actor.agent_detect = Some(AgentDetector::new(
        crate::agent_detect::rules::global(),
        std::time::Instant::now(),
    ));
    assert_eq!(
        actor.apply_hook_state(crate::agent_detect::DetectedState::Working, false),
        Ok(())
    );
}

//! A burst of output and when it is over.

use super::*;

#[test]
fn every_burst_starts_dirty_and_settles_idle() -> Result<(), Box<dyn std::error::Error>> {
    let mut actor = TerminalActor::new(20, 5)?.actor;
    let (sink, mut events) = mpsc::channel(8);
    actor.set_event_sink(sink);
    for chunk in [b"first".as_slice(), b"\r\nsecond"] {
        assert!(!actor.in_output_burst, "a quiet pane has no timer");
        actor.feed_for_test(chunk);
        assert!(matches!(events.try_recv()?, AgentEvent::Dirty));
        actor.maybe_emit_idle();
        assert!(events.try_recv().is_err(), "there was output just now");
        assert!(actor.in_output_burst);
        actor.maybe_emit_idle();
        assert!(matches!(events.try_recv()?, AgentEvent::Idle));
    }
    assert!(!actor.in_output_burst);
    Ok(())
}

#[test]
fn osc_progress_is_mirrored_without_event_listeners() -> Result<(), TerminalActorError> {
    let mut actor = TerminalActor::new(20, 5)?.actor;
    assert!(actor.event_sink.is_none());
    actor.feed_for_test(b"\x1b]9;4;");
    assert!(
        actor.last_progress.is_empty(),
        "a split mark isn't complete"
    );
    actor.feed_for_test(b"3;\x07");
    assert_eq!(actor.last_progress, "4;3;");
    actor.feed_for_test(b"\x1b]9;4;0;\x07");
    assert_eq!(actor.last_progress, "4;0;");
    Ok(())
}

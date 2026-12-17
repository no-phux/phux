use super::*;
use phux_core::process::{ForegroundProcess, ProcessIdentity, TerminalProcessState};
use phux_protocol::ids::{ResourceKey, Revision, SessionKey};

#[test]
fn a_shell_does_not_preserve_its_foreground_job() {
    let mut state = TerminalProcessState::default();
    assert!(shell_issue(&state).is_some());
    state.child = Some(ProcessIdentity {
        pid: 17,
        start_ms: None,
    });
    state.foreground = Some(ForegroundProcess {
        pgid: 17,
        start_ms: None,
        name: Some("zsh".into()),
    });
    assert_eq!(shell_issue(&state), None);
    assert_eq!(
        coverage_issue(&state, Some(RebootAction::Program), Some(17)),
        None
    );
    assert!(coverage_issue(&state, Some(RebootAction::Program), Some(25)).is_some());
    assert!(coverage_issue(&state, Some(RebootAction::Program), None).is_some());
    let Some(mut fg) = state.foreground.take() else {
        panic!("missing fixture foreground")
    };
    fg.pgid = 18;
    state.foreground = Some(fg.clone());
    assert!(
        shell_issue(&state).is_some(),
        "even a second shell is a job"
    );
    fg.pgid = 17;
    fg.name = Some("pi".into());
    state.foreground = Some(fg);
    assert!(shell_issue(&state).is_some(), "exec replaced the shell");
}

#[test]
fn no_optimistic_fallback_from_a_missing_or_refused_plan() -> Result<(), &'static str> {
    let pane = ResourceRecord::new(
        ResourceKey::new([1; 16]).ok_or("invalid test resource key")?,
        SessionKey::new([2; 16]).ok_or("invalid test session key")?,
        Revision::new(1),
    );
    assert!(relevant(&pane));
    assert!(policy_issue(&pane, true, None).is_some());
    for action in [
        RebootAction::Refused,
        RebootAction::Fresh,
        RebootAction::MissingDirectory,
        RebootAction::MissingExecutable,
    ] {
        assert!(policy_issue(&pane, true, Some(action)).is_some());
    }
    for action in [
        RebootAction::Agent,
        RebootAction::Program,
        RebootAction::Legacy,
        RebootAction::Shell,
    ] {
        assert!(policy_issue(&pane, false, Some(action)).is_some());
        assert_eq!(policy_issue(&pane, true, Some(action)), None);
    }
    Ok(())
}

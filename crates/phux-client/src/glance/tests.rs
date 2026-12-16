use super::*;

#[test]
fn fallback_uses_the_first_agent_child_with_a_facet() {
    use phux_protocol::{SessionId, WindowId};

    let window = WindowId::new(1);
    let pane = ResourceId::local(1);
    let mut snapshot = SessionSnapshot::new(SessionId::new(1), window, pane.clone());
    let child = |id| {
        ResourceInfo::new(ResourceId::local(id), window, 0, 0)
            .with_parent(Some(pane.clone()))
            .with_kind(ResourceKind::AgentSession)
    };
    snapshot.resources = vec![
        child(2)
            .with_kind(ResourceKind::Terminal)
            .with_agent(Some(AgentFacet::new("ignored", "working"))),
        child(3),
        child(4).with_agent(Some(AgentFacet::new("first", "blocked"))),
        child(5).with_agent(Some(AgentFacet::new("later", "working"))),
    ];
    let terminal = ResourceInfo::new(pane, window, 80, 24);
    for padding in [0, 253] {
        snapshot.resources.extend(
            (6..6 + padding).map(|id| ResourceInfo::new(ResourceId::local(id), window, 80, 24)),
        );
        let sources = Sources {
            snapshot: &snapshot,
            organization: None,
            agents: &HashMap::new(),
        };
        let row = from_snapshot(&Agents::new(sources), &terminal);
        assert_eq!(row.agent.as_deref(), Some("first blocked"));
        assert_eq!(row.condition, Condition::Waiting);
    }
}

#[test]
fn intake_organization_is_separate_from_attention() {
    let mut glance = SessionGlance {
        to_organize: Some(7),
        running: 7,
        ..SessionGlance::default()
    };
    assert_eq!(glance.needs_you(), 0);
    glance.waiting = 2;
    glance.failed = 1;
    assert_eq!(glance.needs_you(), 3);
    glance.lost = u32::MAX;
    assert_eq!(glance.needs_you(), u32::MAX);
}

#[test]
fn exceptions_sort_before_quiet_work() {
    let mut all = vec![
        Condition::Done,
        Condition::Running,
        Condition::Lost,
        Condition::NotStarted,
        Condition::Waiting,
        Condition::Failed,
    ];
    all.sort();
    assert_eq!(
        all,
        [
            Condition::Waiting,
            Condition::Failed,
            Condition::Lost,
            Condition::Running,
            Condition::NotStarted,
            Condition::Done,
        ]
    );
    assert!(all[..3].iter().all(|c| c.needs_you()));
    assert!(!all[3..].iter().any(|c| c.needs_you()));
}

/// phux-1v7vu.4: a pane a server stop ended read "done" while it waited
/// for `phux restore`.
#[test]
fn a_pane_a_restart_ended_says_so() {
    use phux_protocol::ids::{ActivationId, ResourceKey, Revision, ServerInstance, SessionKey};
    use phux_protocol::wire::frame::ActivationInfo;
    let record = |outcome| {
        let mut activation = ActivationInfo::new(
            ActivationId::new(1),
            ServerInstance::new([1; 16]),
            ExecState::Completed,
        );
        activation.outcome = Some(outcome);
        ResourceRecord::new(
            ResourceKey::new([1; 16]).unwrap(),
            SessionKey::new([2; 16]).unwrap(),
            Revision::new(1),
        )
        .with_activation(Some(activation))
    };
    assert_eq!(
        record_condition(&record(Outcome::Unobserved)),
        (Condition::Done, "stopped by restart".to_owned())
    );
    assert_eq!(
        record_condition(&record(Outcome::Exited(0))),
        (Condition::Done, "done".to_owned())
    );
}

#[test]
fn an_error_exit_or_a_crash_is_a_failure_and_a_kill_is_not() {
    let done = |outcome| activation_condition(ExecState::Completed, Some(outcome)).0;
    assert_eq!(done(Outcome::Exited(0)), Condition::Done);
    assert_eq!(done(Outcome::Exited(1)), Condition::Failed);
    assert_eq!(done(Outcome::Signaled(15)), Condition::Done);
    assert_eq!(done(Outcome::Signaled(11)), Condition::Failed);
    assert_eq!(done(Outcome::Unobserved), Condition::Done);
    assert_eq!(
        activation_condition(ExecState::Lost, None).0,
        Condition::Lost
    );
}

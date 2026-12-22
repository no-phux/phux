//! Additive diagnostic/persistence fields and exact-key resource filtering.
use crate::common::assert_round_trip as roundtrip;
use phux_protocol::{
    api::{LaunchDiagnostic, LaunchStage},
    ids::*,
    wire::frame::*,
};

#[test]
fn durable_resource_filter_roundtrips_in_existing_organization_command() {
    roundtrip(&FrameKind::Command {
        request_id: 1,
        command: Command::GetOrganization {
            filter: OrgFilter::Resource(ResourceKey::new([9; 16]).unwrap()),
            page_size: 2,
            cursor: None,
        },
    });
}
#[test]
fn headless_process_creation_and_exit_use_organization_frames() {
    let session = SessionKey::new([2; 16]).unwrap();
    roundtrip(&FrameKind::Command {
        request_id: 1,
        command: Command::ResourceCreate {
            operation: OperationId::new([5; 16]).unwrap(),
            session,
            kind: ResourceKind::Process,
            launch: Some(Box::new(
                LaunchSpec::new(vec!["/usr/bin/make".to_owned()]).with_cwd(Some("/src".to_owned())),
            )),
            name: None,
            on_exit: ExitPolicy::Retain,
            launch_mode: LaunchMode::Immediate,
            placement: None,
            retain_secs: None,
        },
    });
    let activation = ActivationInfo::new(
        ActivationId::new(1),
        ServerInstance::new([4; 16]),
        ExecState::Completed,
    )
    .with_outcome(Some(Outcome::Exited(2)));
    let row = ResourceRecord::new(
        ResourceKey::new([3; 16]).unwrap(),
        session,
        Revision::new(2),
    )
    .with_kind(ResourceKind::Process)
    .with_on_exit(ExitPolicy::Retain)
    .with_activation(Some(activation));
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(2), 2)
        .with_resources(vec![row]);
    roundtrip(&FrameKind::CommandResult {
        request_id: 2,
        result: CommandResult::OkWith(CommandValue::OrganizationPage(Box::new(page))),
    });
}

#[test]
fn inventory_and_creation_carry_identical_optional_evidence() {
    let activation = ActivationInfo::new(
        ActivationId::new(1),
        ServerInstance::new([4; 16]),
        ExecState::Failed,
    )
    .with_outcome(Some(Outcome::Unobserved))
    .with_evidence(
        Some(LaunchDiagnostic {
            stage: LaunchStage::Exec,
            errno: Some(2),
        }),
        true,
    )
    .with_launch_interrupted(true);
    let resource = ResourceKey::new([3; 16]).unwrap();
    let session = SessionKey::new([2; 16]).unwrap();
    let row =
        ResourceRecord::new(resource, session, Revision::new(2)).with_activation(Some(activation));
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(2), 2)
        .with_resources(vec![row]);
    roundtrip(&FrameKind::CommandResult {
        request_id: 1,
        result: CommandResult::OkWith(CommandValue::OrganizationPage(Box::new(page))),
    });
    let receipt = Committed::new(OperationId::new([5; 16]).unwrap(), Revision::new(2))
        .with_creation(None, None, None, Some(activation));
    roundtrip(&FrameKind::CommandResult {
        request_id: 2,
        result: CommandResult::OkWith(CommandValue::Committed(Box::new(receipt))),
    });
}

#[test]
fn a_server_stop_is_told_from_a_failed_launch() {
    let row = |state, outcome, interrupted, kind| {
        ResourceRecord::new(
            ResourceKey::new([3; 16]).unwrap(),
            SessionKey::new([2; 16]).unwrap(),
            Revision::new(2),
        )
        .with_kind(kind)
        .with_activation(Some(
            ActivationInfo::new(ActivationId::new(1), ServerInstance::new([4; 16]), state)
                .with_outcome(Some(outcome))
                .with_launch_interrupted(interrupted),
        ))
        .ended_by_restart()
    };
    let (terminal, agent) = (ResourceKind::Terminal, ResourceKind::AgentSession);
    assert!(row(
        ExecState::Completed,
        Outcome::Unobserved,
        false,
        terminal
    ));
    assert!(row(ExecState::Failed, Outcome::Unobserved, true, terminal));
    assert!(!row(
        ExecState::Failed,
        Outcome::Unobserved,
        false,
        terminal
    ));
    assert!(!row(ExecState::Failed, Outcome::Unobserved, true, agent));
    assert!(!row(
        ExecState::Completed,
        Outcome::Exited(0),
        false,
        terminal
    ));
}

use super::*;
use phux_core::{ExecState, ExitOutcome, LaunchSpec, Outcome, ResourceKind};

fn running_process() -> (ServerState, phux_core::ids::ResourceId) {
    let mut s = ServerState::new();
    let session = s.seed_empty_session("jobs").unwrap();
    let commit = s
        .commit(
            Op::ResourceCreate {
                session: s.registry().session_key(session),
                placement: None,
                resource: phux_core::NewResource {
                    kind: ResourceKind::Process,
                    name: None,
                    launch: Some(LaunchSpec::Process(phux_core::ProcessLaunch {
                        argv: vec!["/usr/bin/true".to_owned()],
                        cwd: Some("/".into()),
                        env: Vec::new(),
                    })),
                    on_exit: phux_core::ExitPolicy::Retain,
                    parent: None,
                    launch_mode: phux_core::LaunchMode::Immediate,
                },
            },
            &phux_core::Actor::owner(),
        )
        .unwrap();
    let (_, id) = commit.handles.resources_added[0];
    s.activation_started(s.activation_token(id).unwrap(), None);
    assert!(s.has_live_activation());
    assert!(s.registry().terminal(id).is_none());
    assert!(s.resources().handle(id).is_none());
    assert!(s.session_resources(session).is_empty());
    assert!(
        s.build_session_snapshot(session)
            .unwrap()
            .resources
            .is_empty()
    );
    s.intern_upgrade_wires();
    assert!(s.idspace.resource_wire(id).is_none());
    (s, id)
}

#[test]
fn process_exit_is_durable_without_an_engine_and_cannot_relaunch() {
    let (mut s, id) = running_process();
    let token = s.activation_token(id).unwrap();
    let exit = ExitOutcome::exited(7);
    s.activation_ended(token, exit, false);
    assert!(!s.has_live_activation());
    let record = s.registry().record(id).unwrap();
    assert!(record.durable_result);
    let activation = record.activation.as_ref().unwrap();
    assert_eq!(activation.state, ExecState::Completed);
    assert_eq!(activation.outcome, Some(Outcome::Exit(exit)));
    let relaunch = Op::ResourceRelaunch {
        resource: record.key,
        expected: record.revision,
        launch: None,
    };
    for operation in [
        phux_core::OperationId::from_bytes([7; 16]),
        record.provenance.operation,
    ] {
        assert!(matches!(
            launch_refusal(&s, operation, &relaunch),
            Some(Refusal::Unsupported { .. })
        ));
    }
}

#[test]
fn a_running_process_without_durable_identity_remains_unresolved_on_restart() {
    let (mut s, id) = running_process();
    let counts = s.reconcile_with(None, |_| panic!("no identity to probe"));
    assert_eq!(counts.unresolved, 1);
    let activation = s
        .registry()
        .record(id)
        .unwrap()
        .activation
        .as_ref()
        .unwrap();
    assert_eq!(activation.state, ExecState::Lost);
    assert_eq!(activation.outcome, None);
}

#[test]
fn replaying_process_creation_still_requires_the_local_owner() {
    use phux_protocol::policy::TransportType;
    use phux_protocol::wire::frame::{Command, ExitPolicy, LaunchMode};

    let (mut s, id) = running_process();
    let record = s.registry().record(id).unwrap();
    assert!(s.org().receipt(&record.provenance.operation).is_some());
    let request = Command::ResourceCreate {
        operation: ow::operation(record.provenance.operation).unwrap(),
        session: ow::session_key(record.session).unwrap(),
        kind: crate::id_bridge::wire_kind(record.kind),
        launch: record.launch.as_ref().map(ow::launch).map(Box::new),
        name: None,
        on_exit: ExitPolicy::Retain,
        launch_mode: LaunchMode::Immediate,
        placement: None,
    };
    let activation = record.activation.as_ref().unwrap();
    let stop = Command::ProcessStop {
        operation: phux_protocol::ids::OperationId::new([12; 16]).unwrap(),
        resource: ow::resource_key(record.key).unwrap(),
        instance: phux_protocol::ids::ServerInstance::new(*activation.instance.as_bytes()),
        activation: ow::activation_id(activation.id),
    };
    let client = s.clients_mut().new_client_id();
    s.set_connection_grant(client, crate::policy::ConnectionGrant::owner());
    s.clients_mut()
        .set_peer_identity(client, crate::test_support::peer(TransportType::UnixSocket));
    admit_request(&s, client, &request).unwrap();
    admit_request(&s, client, &stop).unwrap();
    s.clients_mut()
        .set_peer_identity(client, crate::test_support::peer(TransportType::Localhost));
    assert!(matches!(
        admit_request(&s, client, &stop),
        Err(Refusal::Unauthorized {
            verb: phux_core::Verb::Terminate
        })
    ));
    assert!(matches!(
        admit_request(&s, client, &request),
        Err(Refusal::Unauthorized {
            verb: phux_core::Verb::Create
        })
    ));
}

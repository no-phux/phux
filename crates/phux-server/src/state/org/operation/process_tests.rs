use super::*;
use phux_core::{ExecState, ExitOutcome, LaunchSpec, Outcome, ResourceKind};

fn running_process() -> Result<(ServerState, phux_core::ids::ResourceId), String> {
    let mut s = ServerState::new();
    let session = s.seed_empty_session("jobs").ok_or("missing jobs session")?;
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
        .map_err(|err| format!("process creation failed: {err:?}"))?;
    let (_, id) = commit.handles.resources_added[0];
    s.activation_started(
        s.activation_token(id).ok_or("missing activation token")?,
        None,
    );
    assert!(s.has_live_activation());
    assert!(s.registry().terminal(id).is_none());
    assert!(s.resources().handle(id).is_none());
    assert!(s.session_resources(session).is_empty());
    assert!(
        s.build_session_snapshot(session)
            .ok_or("missing session snapshot")?
            .resources
            .is_empty()
    );
    s.intern_upgrade_wires();
    assert!(s.idspace.resource_wire(id).is_none());
    Ok((s, id))
}

#[test]
fn process_exit_is_durable_without_an_engine_and_cannot_relaunch() -> Result<(), String> {
    let (mut s, id) = running_process()?;
    let token = s.activation_token(id).ok_or("missing activation token")?;
    let exit = ExitOutcome::exited(7);
    s.activation_ended(token, exit, false);
    assert!(!s.has_live_activation());
    let record = s.registry().record(id).ok_or("missing process record")?;
    assert!(record.durable_result);
    let activation = record.activation.as_ref().ok_or("missing activation")?;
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
    Ok(())
}

#[test]
fn a_running_process_without_durable_identity_remains_unresolved_on_restart() -> Result<(), String>
{
    let (mut s, id) = running_process()?;
    let counts = s.reconcile_with(None, |_| panic!("no identity to probe"));
    assert_eq!(counts.unresolved, 1);
    let activation = s
        .registry()
        .record(id)
        .ok_or("missing process record")?
        .activation
        .as_ref()
        .ok_or("missing activation")?;
    assert_eq!(activation.state, ExecState::Lost);
    assert_eq!(activation.outcome, None);
    Ok(())
}

#[test]
fn replaying_process_creation_still_requires_the_local_owner() -> Result<(), String> {
    use phux_protocol::policy::TransportType;
    use phux_protocol::wire::frame::{Command, ExitPolicy, LaunchMode};

    let (mut s, id) = running_process()?;
    let record = s.registry().record(id).ok_or("missing process record")?;
    assert!(s.org().receipt(&record.provenance.operation).is_some());
    let request = Command::ResourceCreate {
        operation: ow::operation(record.provenance.operation).ok_or("invalid operation id")?,
        session: ow::session_key(record.session).ok_or("invalid session key")?,
        kind: crate::id_bridge::wire_kind(record.kind),
        launch: record.launch.as_ref().map(ow::launch).map(Box::new),
        name: None,
        on_exit: ExitPolicy::Retain,
        launch_mode: LaunchMode::Immediate,
        placement: None,
        retain_secs: None,
    };
    let activation = record.activation.as_ref().ok_or("missing activation")?;
    let stop = Command::ProcessStop {
        operation: phux_protocol::ids::OperationId::new([12; 16])
            .ok_or("invalid stop operation id")?,
        resource: ow::resource_key(record.key).ok_or("invalid resource key")?,
        instance: phux_protocol::ids::ServerInstance::new(*activation.instance.as_bytes()),
        activation: ow::activation_id(activation.id),
    };
    let client = s.clients_mut().new_client_id();
    s.set_connection_grant(client, crate::policy::ConnectionGrant::owner());
    s.clients_mut()
        .set_peer_identity(client, crate::test_support::peer(TransportType::UnixSocket));
    assert_eq!(admit_request(&s, client, &request), Ok(()));
    assert_eq!(admit_request(&s, client, &stop), Ok(()));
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
    Ok(())
}

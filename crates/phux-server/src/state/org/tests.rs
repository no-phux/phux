use std::sync::atomic::Ordering;

use super::*;

/// The arrangement `session` names.
fn arrangement_of(state: &ServerState, session: SessionId) -> phux_core::Arrangement {
    let key = state
        .registry()
        .session(session)
        .and_then(|s| s.arrangement)
        .expect("every session has an arrangement");
    state.org().arrangement(&key).cloned().expect("arrangement")
}

/// A session created with its first terminal shows it in one group from
/// the creating commit on; an empty session's arrangement has no groups.
#[test]
fn a_launched_session_is_created_with_its_terminal_arranged() {
    let mut state = ServerState::new();
    let (session, terminal) = state.seed_session("work");
    let key = state.registry().record(terminal).expect("record").key;
    let arrangement = arrangement_of(&state, session);
    assert_eq!(arrangement.revision, phux_core::Revision::FIRST);
    assert_eq!(arrangement.groups.len(), 1);
    assert_eq!(arrangement.groups[0].name, None);
    assert_eq!(arrangement.resources(), vec![key]);

    let empty = state.seed_empty_session("empty").expect("empty session");
    assert!(arrangement_of(&state, empty).groups.is_empty());
}

/// `create_child` gives an agent session the facet its launch names, with no
/// activity state, exactly as the agent-session create it replaced did, and
/// records it running under its parent in the parent's session.
#[test]
fn a_child_agent_session_starts_with_its_launch_facet_and_no_state() {
    let mut state = ServerState::new();
    let (session, parent) = state.seed_session("work");
    let launch = LaunchSpec::Agent(phux_core::resource::AgentLaunch {
        provider: "claude".to_owned(),
        native_id: Some("native-1".to_owned()),
    });
    let agent = state
        .create_child(parent, NewResource::child(launch, None), &Actor::owner())
        .expect("created");
    let descriptor = state.registry().resource(agent).expect("descriptor");
    assert_eq!(descriptor.parent, Some(parent));
    assert_eq!(
        descriptor.agent,
        Some(phux_core::AgentFacet {
            provider: "claude".to_owned(),
            native_id: Some("native-1".to_owned()),
            state: None,
        })
    );
    let record = state.registry().record(agent).expect("record");
    assert_eq!(record.on_exit, ExitPolicy::Remove);
    assert_eq!(state.registry().session_of(agent), Some(session));
}

#[test]
fn a_failed_store_write_refuses_and_leaves_memory_unchanged() {
    let mut state = ServerState::new();
    let (session, terminal) = state.seed_session("work");
    let store = MemOrgStore::default();
    let fail = store.fail_commits();
    state.set_org_store(Box::new(store));
    let before = state.org().clone();
    let wire_before = state.idspace.session_wire(session);

    fail.store(true, Ordering::Relaxed);
    let refused = state.commit(
        Op::SessionCreate {
            name: "other".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: phux_core::Attrs::default(),
            resource: None,
        },
        &Actor::owner(),
    );
    assert!(
        matches!(refused, Err(Refusal::StoreFailure { .. })),
        "{refused:?}"
    );
    state.retire_record(terminal, ExitOutcome::exited(0));
    assert_eq!(state.org(), &before, "no record moved");
    assert!(state.registry().record(terminal).is_some());
    assert_eq!(state.idspace.session_wire(session), wire_before);

    fail.store(false, Ordering::Relaxed);
    state.retire_record(terminal, ExitOutcome::exited(0));
    assert!(state.registry().record(terminal).is_none());
}

#[test]
fn a_committed_launch_without_durable_process_evidence_remains_unresolved() {
    let mut state = ServerState::new();
    let (_, terminal) = state.seed_session("work");
    let before = state
        .registry()
        .record(terminal)
        .unwrap()
        .activation
        .clone()
        .unwrap();
    assert_eq!(before.state, ExecState::Starting);
    assert!(before.host_proc.is_none());
    let counts = state.reconcile_with(None, |_| panic!("must not probe"));
    let after = state
        .registry()
        .record(terminal)
        .unwrap()
        .activation
        .clone()
        .unwrap();
    assert_eq!(after.state, ExecState::Lost);
    assert_eq!(after.outcome, None);
    assert_eq!(counts.unresolved, 1);
    assert_eq!(counts.unobserved, 0);
    assert_eq!(
        state.reconcile_with(None, |_| panic!("must not probe")),
        Reconciled::default()
    );
}

#[test]
fn executor_reports_are_refused_from_a_client() {
    let mut state = ServerState::new();
    let (_, terminal) = state.seed_session("work");
    let record = state.registry().record(terminal).unwrap().clone();
    let refused = state.commit(
        Op::ActivationLost {
            resource: record.key,
            activation: phux_core::ActivationId::FIRST,
        },
        &Actor::owner(),
    );
    assert!(matches!(refused, Err(Refusal::Unauthorized { .. })));
}

#[test]
fn a_remove_policy_exit_removes_the_record_and_an_ephemeral_session() {
    let mut state = ServerState::new();
    let (session, terminal) = state
        .create_terminal(
            TerminalTarget::NewSession {
                name: "quick",
                lifetime: SessionLifetime::Ephemeral,
            },
            TerminalLaunch::default(),
            ExitPolicy::Remove,
            &Actor::owner(),
        )
        .unwrap();
    state.activation_started(state.activation_token(terminal).unwrap(), None);
    assert!(state.has_live_activation());
    state.activation_ended(
        state.activation_token(terminal).unwrap(),
        ExitOutcome::exited(0),
        false,
    );
    assert!(state.registry().record(terminal).is_none());
    assert!(state.registry().session(session).is_none());
    assert!(!state.has_live_activation());
}

#[test]
fn a_retain_policy_exit_keeps_the_record_with_its_outcome() {
    let mut state = ServerState::new();
    let (_, terminal) = state
        .create_terminal(
            TerminalTarget::NewSession {
                name: "kept",
                lifetime: SessionLifetime::Persistent,
            },
            TerminalLaunch::default(),
            ExitPolicy::Retain,
            &Actor::owner(),
        )
        .unwrap();
    state.activation_ended(
        state.activation_token(terminal).unwrap(),
        ExitOutcome::exited(3),
        false,
    );
    let record = state.registry().record(terminal).expect("retained");
    let activation = record.activation.as_ref().unwrap();
    assert_eq!(activation.state, ExecState::Completed);
    assert_eq!(
        activation.outcome,
        Some(Outcome::Exit(ExitOutcome::exited(3)))
    );
}

/// ADR-0163 §8: every journaled organization event names a principal:
/// the one the committing connection authenticated as, or the server.
#[test]
fn every_journaled_organization_event_names_its_principal() {
    use phux_protocol::wire::frame::AgentEvent;

    let mut state = ServerState::new();
    let (session, terminal) = state.seed_session("work");
    let owner = ClientId(1);
    state.set_connection_grant(owner, crate::policy::ConnectionGrant::owner());
    let workload = ClientId(2);
    let workload_id = format!("sha256:{}", "a".repeat(64));
    state.set_connection_grant(
        workload,
        crate::policy::ConnectionGrant::scoped(
            phux_protocol::scope::TerminalScopeSet::parse_all(&["*@global"]).unwrap(),
            Some(workload_id.clone()),
        )
        .unwrap(),
    );
    let first = state.journal.head() + 1;

    let key = state.registry().session_key(session).unwrap();
    let rename = Command {
        operation: state.mint_operation(),
        op: Op::SessionRename {
            session: key,
            name: "renamed".to_owned(),
        },
    };
    let as_owner = state.actor_for(owner);
    state
        .commit_command_from(&rename, &as_owner, Some(owner))
        .unwrap();
    let create = Command {
        operation: state.mint_operation(),
        op: Op::SessionCreate {
            name: "made-by-automation".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: phux_core::Attrs::default(),
            resource: None,
        },
    };
    let as_workload = state.actor_for(workload);
    assert_eq!(
        as_workload.principal,
        PrincipalId::Credential(workload_id.clone())
    );
    state
        .commit_command_from(&create, &as_workload, Some(workload))
        .unwrap();
    state.retire_record(terminal, ExitOutcome::exited(0));

    let principals: Vec<_> = state
        .journal
        .retained()
        .filter(|entry| entry.seq() >= first)
        .filter(|entry| !matches!(entry.event, AgentEvent::TerminalControl { .. }))
        .map(|entry| {
            entry
                .stamp
                .actor
                .as_ref()
                .and_then(phux_protocol::wire::frame::ActorRef::principal)
                .unwrap_or_else(|| panic!("no principal on {:?}", entry.event))
        })
        .collect();
    let id = |principal: PrincipalId| crate::org_wire::principal_id(&principal).unwrap();
    assert!(principals.len() >= 3, "{principals:?}");
    assert!(principals.contains(&id(PrincipalId::Owner)));
    assert!(principals.contains(&id(PrincipalId::Credential(workload_id))));
    assert!(principals.contains(&id(PrincipalId::System)));
}

#[test]
fn shutdown_leaves_records_for_the_next_start() {
    let mut state = ServerState::new();
    let (_, terminal) = state.seed_session("work");
    state.begin_shutdown();
    state.retire_record(terminal, ExitOutcome::exited(0));
    assert!(state.registry().record(terminal).is_some());
}

/// A cold start gives a pane the id it last had when it next launches, and
/// a pane created first gets an id past every saved one.
#[test]
fn a_cold_start_gives_each_pane_its_saved_id_back() {
    let mut state = ServerState::new();
    let (_, kept) = state.seed_session("work");
    let (_, fresh) = state.seed_session("other");
    let record = state.registry().record(kept).unwrap().clone();
    let Some(LaunchSpec::Terminal(launch)) = record.launch else {
        panic!("terminal launch");
    };
    state
        .commit_system(Op::ResourceLaunchReported {
            resource: record.key,
            activation: record.activation.unwrap().id,
            launch: LaunchSpec::Terminal(phux_core::TerminalLaunch {
                pane_id: Some(7),
                ..launch
            }),
        })
        .unwrap();
    state.reserve_pane_ids();
    let wire = phux_protocol::ids::ResourceId::local;
    assert_eq!(state.idspace.intern_resource(fresh), wire(8));
    assert_eq!(state.idspace.intern_resource(kept), wire(7));
}

#[test]
fn ensure_storage_refusal_publishes_neither_resolution_nor_creation_receipt() {
    let mut state = ServerState::new();
    state.seed_empty_session("existing").expect("seed");
    let store = MemOrgStore::default();
    let fail = store.fail_commits();
    state.set_org_store(Box::new(store));
    for name in ["existing", "absent"] {
        let operation = state.mint_operation();
        let command = Command {
            operation,
            op: Op::SessionEnsure {
                name: name.to_owned(),
                lifetime: SessionLifetime::Persistent,
                attrs: phux_core::Attrs::default(),
                resource: None,
            },
        };
        let before = state.org().clone();
        fail.store(true, Ordering::Relaxed);
        assert!(matches!(
            state.commit_command(&command, &Actor::owner()),
            Err(Refusal::StoreFailure { .. })
        ));
        assert_eq!(state.org(), &before);
        assert!(state.org().receipt(&operation).is_none());
        fail.store(false, Ordering::Relaxed);
        let committed = state
            .commit_command(&command, &Actor::owner())
            .expect("retry");
        assert!(
            matches!(committed.applied.reply, phux_core::Reply::Ensured { created, .. } if created == (name == "absent"))
        );
        let replay = state
            .commit_command(&command, &Actor::owner())
            .expect("replay");
        assert!(replay.applied.replayed);
        assert_eq!(replay.applied.reply, committed.applied.reply);
    }
}

/// Two agents a damaged store has name each other as parent. Each waits for
/// what is bound to it to go first, and neither is bound to the other.
#[test]
fn two_records_that_name_each_other_can_both_be_retired() -> Result<(), String> {
    let mut state = ServerState::new();
    let (_, terminal) = state.seed_session("work");
    let agent = |state: &mut ServerState| -> Result<ResourceKey, String> {
        let launch = LaunchSpec::Agent(phux_core::resource::AgentLaunch {
            provider: "claude".to_owned(),
            native_id: None,
        });
        let id = state
            .create_child(terminal, NewResource::child(launch, None), &Actor::owner())
            .map_err(|refusal| refusal.to_string())?;
        let record = state.registry().record(id);
        Ok(record.ok_or("an agent has a record")?.key)
    };
    let pair = [agent(&mut state)?, agent(&mut state)?];
    let org = state.org();
    let mut resources: Vec<_> = org.resources().cloned().collect();
    for row in &mut resources {
        if let Some(at) = pair.iter().position(|key| *key == row.key) {
            row.provenance.parent = Some(pair[1 - at]);
        }
    }
    let org = phux_core::Org::restore(
        *org.authority(),
        org.instance(),
        org.sessions().cloned(),
        resources,
        org.arrangements().cloned(),
        [],
    );
    let org = org.map_err(|broken| format!("1.x opens this store: {broken}"))?;
    state.sessions.registry = phux_core::Registry::new(org);
    for key in pair {
        let id = state.registry().resource_id(&key).ok_or("it is live")?;
        assert_eq!(state.registry().children(id), []);
        state.retire_record(id, ExitOutcome::exited(0));
        assert!(state.org().resource(&key).is_none(), "it waits for nothing");
    }
    assert!(!state.has_pending_activation_reports());
    Ok(())
}

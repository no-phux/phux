use super::*;

#[test]
fn lookup_refuses_another_sessions_creation_receipt() {
    use phux_protocol::ids::ResourceKind;
    use phux_protocol::wire::frame::{CreatePlacement, ExitPolicy, LaunchMode};
    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let open = |n, name: &str| session_create(n, name, false);
        let origin = committed(handle(&state, CLIENT, open(1, "origin"), &root))
            .session
            .unwrap();
        let other = committed(handle(&state, CLIENT, open(2, "other"), &root))
            .session
            .unwrap();
        let created = committed(handle(
            &state,
            CLIENT,
            Command::ResourceCreate {
                placement: Some(Box::new(CreatePlacement::NewGroup)),
                operation: op(3),
                session: origin,
                kind: ResourceKind::Terminal,
                launch: Some(Box::new(LaunchSpec::new(Vec::new()))),
                name: None,
                on_exit: ExitPolicy::Retain,
                launch_mode: LaunchMode::Immediate,
                retain_secs: None,
            },
            &root,
        ));
        assert!(created.entry.is_some());
        assert!(matches!(
            handle(
                &state,
                CLIENT,
                Command::GetCreation {
                    operation: op(3),
                    session: other,
                },
                &root,
            ),
            CommandResult::Refused(WireRefusal::NotFound)
        ));
        assert_eq!(
            committed(handle(
                &state,
                CLIENT,
                Command::GetCreation {
                    operation: op(3),
                    session: origin,
                },
                &root,
            ))
            .resource,
            created.resource
        );
    });
}

#[test]
fn create_rename_and_page_round_trip_with_typed_refusals() {
    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let create = |n, name: &str| Command::SessionCreate {
            operation: op(n),
            name: name.to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: vec![("project".to_owned(), "phux".to_owned())],
            launch: Some(Box::new(LaunchSpec::new(Vec::new()))),
        };
        let receipt = committed(handle(&state, CLIENT, create(1, "work"), &root));
        let session = receipt.session.expect("created session");
        let target = receipt.target.expect("a launched resource");
        assert_eq!(receipt.revision, Revision::new(1));

        // A retry with the same id and payload replays; another payload
        // under that id is a duplicate.
        assert_eq!(
            committed(handle(&state, CLIENT, create(1, "work"), &root)).session,
            Some(session)
        );
        assert_eq!(
            handle(&state, CLIENT, create(1, "other"), &root),
            CommandResult::Refused(WireRefusal::DuplicateOperation)
        );
        assert_eq!(
            handle(&state, CLIENT, create(2, "work"), &root),
            CommandResult::Refused(WireRefusal::NameTaken)
        );

        let listing = page(&state, OrgFilter::Session(session));
        assert_eq!(listing.sessions.len(), 1);
        let record = listing.sessions[0].clone();
        assert_eq!(record.name, "work");
        assert_eq!(record.members, 1);
        assert_eq!(
            record.attrs,
            vec![("project".to_owned(), "phux".to_owned())]
        );
        assert!(
            record.arrangement.is_some(),
            "every session has an arrangement"
        );
        assert_eq!(listing.resources.len(), 1);
        let activation = listing.resources[0].activation.expect("activation");
        assert_eq!(activation.state, ExecState::Running, "the launch ran");
        assert_eq!(listing.resources[0].live, Some(target.resource));
        assert!(
            listing.inbox.is_some(),
            "the owner sees the Inbox designation"
        );

        let rename = Command::SessionRename {
            operation: op(4),
            session,
            name: "renamed".to_owned(),
        };
        let renamed = committed(handle(&state, CLIENT, rename, &root));
        assert_eq!(renamed.revision.get(), record.revision.get() + 1);
        assert!(state.with(|s| s.sessions().by_name("renamed").is_some()));

        let link = |n: u8, project: Option<&str>| Command::SessionSetProject {
            operation: op(n),
            session,
            project: project.map(str::to_owned),
        };
        let linked = committed(handle(&state, CLIENT, link(5, Some("other")), &root));
        assert_eq!(linked.revision.get(), renamed.revision.get() + 1);
        let attrs = page(&state, OrgFilter::Session(session)).sessions[0]
            .attrs
            .clone();
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        assert_eq!(
            attrs,
            vec![pair("project.link", "other"), pair("project", "phux")],
            "the link rides beside the create's free-text label"
        );
        for (n, bad) in [(6, " "), (8, " other"), (9, "other ")] {
            assert!(matches!(
                handle(&state, CLIENT, link(n, Some(bad)), &root),
                CommandResult::Refused(WireRefusal::InvalidArgument { .. })
            ));
        }
        let cleared = committed(handle(&state, CLIENT, link(7, None), &root));
        assert_eq!(cleared.revision.get(), linked.revision.get() + 1);
        assert_eq!(
            page(&state, OrgFilter::Session(session)).sessions[0].attrs,
            vec![pair("project", "phux")],
            "unlinking leaves the label"
        );
    });
}

#[test]
fn a_deferred_create_stays_dormant_until_relaunched_with_its_provenance() {
    use phux_protocol::wire::frame::{LaunchMode, RESOURCE_AGENT_SESSION_KEY, Scope};

    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let (session, _) = state.with_mut(|s| s.seed_session("work"));
        let session =
            state.with(|s| ow::session_key(s.registry().session_key(session).unwrap()).unwrap());
        let provenance = br#"{"plugin_id":"p","integration_id":"i","native_id":"n"}"#;
        let create = Command::ResourceCreate {
            placement: None,
            operation: op(1),
            session,
            kind: phux_protocol::ids::ResourceKind::Terminal,
            launch: Some(Box::new(
                LaunchSpec::new(vec!["sh".to_owned()]).with_restore(Some(provenance.to_vec())),
            )),
            name: None,
            on_exit: phux_protocol::wire::frame::ExitPolicy::Remove,
            launch_mode: LaunchMode::Deferred,
            retain_secs: None,
        };
        let receipt = committed(handle(&state, CLIENT, create, &root));
        let resource = receipt.resource.expect("a record");
        assert!(receipt.target.is_none(), "nothing launched");
        let listing = page(&state, OrgFilter::Session(session));
        let record = listing
            .resources
            .iter()
            .find(|r| r.key == resource)
            .expect("listed")
            .clone();
        assert!(record.activation.is_none(), "dormant: no activation");
        assert!(record.live.is_none(), "dormant: no live handle");

        // Dormant intent is inert: with no current trusted template for its
        // integration, an ordinary relaunch never runs the stored argv.
        let relaunch = Command::ResourceRelaunch {
            operation: op(2),
            resource,
            expected: record.revision,
        };
        assert!(matches!(
            handle(&state, CLIENT, relaunch, &root),
            CommandResult::Refused(_)
        ));
        let key = phux_core::ResourceKey::from_bytes(*resource.as_bytes());
        let stored = state.with(|s| {
            let record = s.org().resource(&key).unwrap();
            assert!(record.activation.is_none(), "a refusal starts nothing");
            record.launch.clone()
        });
        // The exact recipe once admitted (owner approval or a template).
        let admitted = phux_core::Command {
            operation: ow::core_operation(&op(3)),
            op: phux_core::Op::ResourceRelaunch {
                resource: key,
                expected: ow::core_revision(record.revision),
                launch: stored,
            },
        };
        assert!(matches!(
            crate::state::org_operation::relaunch_admitted(&state, CLIENT, admitted, &root),
            CommandResult::Accepted { .. }
        ));
        let wire = state.with_mut(|s| {
            let key = phux_core::ResourceKey::from_bytes(*resource.as_bytes());
            let id = s.registry().resource_id(&key).unwrap();
            assert!(
                s.registry().record(id).unwrap().activation.is_some(),
                "the relaunch started an activation"
            );
            s.idspace.intern_resource(id)
        });
        assert_eq!(
            state.with(|s| s
                .metadata()
                .get(&Scope::Resource(wire), RESOURCE_AGENT_SESSION_KEY)),
            Some(provenance.to_vec()),
            "the launch installs the stored agent-session provenance"
        );
    });
}

/// A `resource:` grant names the record, not an activation: it admits
/// the relaunch of a dormant record and the live handle that relaunch
/// starts, which no `terminal:` id could have named in advance.
#[test]
fn a_resource_key_grant_reaches_the_activation_a_relaunch_starts() {
    use phux_protocol::scope::TerminalScopeSet;
    use phux_protocol::wire::frame::LaunchMode;

    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let (session, _) = state.with_mut(|s| s.seed_session("work"));
        let session =
            state.with(|s| ow::session_key(s.registry().session_key(session).unwrap()).unwrap());
        let create = Command::ResourceCreate {
            placement: None,
            operation: op(1),
            session,
            kind: phux_protocol::ids::ResourceKind::Terminal,
            // The current default-shell template: a delegated caller can
            // relaunch only what a current trusted template admits.
            launch: Some(Box::new(LaunchSpec::new(Vec::new()))),
            name: None,
            on_exit: phux_protocol::wire::frame::ExitPolicy::Remove,
            launch_mode: LaunchMode::Deferred,
            retain_secs: None,
        };
        let resource = committed(handle(&state, CLIENT, create, &root))
            .resource
            .expect("a record");
        let grant = crate::policy::ConnectionGrant::scoped(
            TerminalScopeSet::parse_all(&[&format!("*@resource:{resource}")]).unwrap(),
            Some("sha256:test".to_owned()),
        )
        .unwrap();
        let allowed = |s: &crate::state::ServerState, command: &Command| {
            crate::policy::enforce(s, CLIENT, &grant, crate::policy::Request::Command(command))
                .is_ok()
        };
        let record = page(&state, OrgFilter::Session(session))
            .resources
            .into_iter()
            .find(|r| r.key == resource)
            .expect("listed");
        let relaunch = Command::ResourceRelaunch {
            operation: op(2),
            resource,
            expected: record.revision,
        };
        assert!(state.with(|s| allowed(s, &relaunch)));
        assert!(matches!(
            handle(&state, CLIENT, relaunch, &root),
            CommandResult::Accepted { .. }
        ));
        let (live, other) = state.with_mut(|s| {
            let key = phux_core::ResourceKey::from_bytes(*resource.as_bytes());
            let id = s.registry().resource_id(&key).unwrap();
            let (_, sibling) = s.seed_session("elsewhere");
            (
                s.idspace.intern_resource(id),
                s.idspace.intern_resource(sibling),
            )
        });
        let screen = |terminal_id| Command::GetScreen {
            terminal_id,
            request_scrollback: None,
            cells: false,
            format: 0,
        };
        state.with(|s| {
            assert!(allowed(s, &screen(live)), "the new activation's handle");
            assert!(!allowed(s, &screen(other)), "another record's handle");
        });
    });
}

#[test]
fn ensure_is_journaled_exact_and_never_reseeds_an_existing_session() {
    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let ensure = |n, lifetime, launched: bool| Command::SessionEnsure {
            operation: op(n),
            name: "ensured".to_owned(),
            lifetime,
            attrs: vec![("project".to_owned(), format!("created-{n}"))],
            launch: launched.then(|| Box::new(LaunchSpec::new(Vec::new()))),
        };
        let first = committed(handle(
            &state,
            CLIENT,
            ensure(70, SessionLifetime::Persistent, false),
            &root,
        ));
        assert_eq!(first.ensured_created, Some(true));
        let original = first.session.expect("exact session");
        let duplicate = committed(handle(
            &state,
            CLIENT,
            ensure(71, SessionLifetime::Ephemeral, true),
            &root,
        ));
        assert_eq!(duplicate.session, Some(original));
        assert_eq!(duplicate.ensured_created, Some(false));
        state.with(|s| {
            let session = s.org().session(&ow::core_session_key(&original)).unwrap();
            assert_eq!(session.lifetime, phux_core::SessionLifetime::Persistent);
            assert_eq!(session.attrs.project.as_deref(), Some("created-70"));
            assert!(session.members.is_empty());
            assert!(s.org().receipt(&ow::core_operation(&op(71))).is_some());
        });
        committed(handle(
            &state,
            CLIENT,
            Command::SessionDelete {
                operation: op(72),
                session: original,
            },
            &root,
        ));
        let replacement = committed(handle(
            &state,
            CLIENT,
            ensure(73, SessionLifetime::Persistent, false),
            &root,
        ));
        assert_ne!(replacement.session, Some(original));
        let replay = committed(handle(
            &state,
            CLIENT,
            ensure(70, SessionLifetime::Persistent, false),
            &root,
        ));
        assert_eq!(replay.session, Some(original));
        assert_eq!(replay.ensured_created, Some(true));
        assert!(replay.replayed);
        assert_eq!(
            handle(
                &state,
                CLIENT,
                ensure(70, SessionLifetime::Ephemeral, true),
                &root
            ),
            CommandResult::Refused(WireRefusal::DuplicateOperation)
        );
    });
}

#[test]
fn revoked_authority_cannot_replay_or_resolve_a_named_session() {
    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let ensure = |n| Command::SessionEnsure {
            operation: op(n),
            name: "private".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Vec::new(),
            launch: None,
        };
        let original = committed(handle(&state, CLIENT, ensure(80), &root));
        state.with_mut(|s| s.mark_connection_revoked(CLIENT, crate::policy::Revocation::Revoked));
        for operation in [80, 81] {
            assert!(matches!(
                handle(&state, CLIENT, ensure(operation), &root),
                CommandResult::Refused(WireRefusal::Unauthorized { .. })
            ));
        }
        state.with(|s| {
            assert!(
                s.org()
                    .session(&ow::core_session_key(&original.session.unwrap()))
                    .is_some()
            );
            assert!(s.org().receipt(&ow::core_operation(&op(81))).is_none());
        });
    });
}

#[test]
fn disconnected_caller_cannot_adopt_owner_authority_for_ensure_replay() {
    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let ensure = || Command::SessionEnsure {
            operation: op(82),
            name: "disconnected".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Vec::new(),
            launch: None,
        };
        committed(handle(&state, CLIENT, ensure(), &root));
        state.with_mut(|s| s.remove_peer_identity(CLIENT));
        assert!(matches!(
            super::super::handle(&state, CLIENT, ensure(), &root),
            CommandResult::Refused(WireRefusal::Unauthorized { .. })
        ));
    });
}

#[test]
fn narrowed_current_grant_cannot_replay_a_previously_authorized_ensure() {
    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let ensure = || Command::SessionEnsure {
            operation: op(83),
            name: "narrowed".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Vec::new(),
            launch: None,
        };
        let receipt = committed(handle(&state, CLIENT, ensure(), &root));
        let scope = format!("inventory@session:{}", receipt.session.unwrap());
        let grant = crate::policy::ConnectionGrant::scoped(
            phux_protocol::scope::TerminalScopeSet::parse_all(&[scope.as_str()]).unwrap(),
            Some("sha256:narrowed".to_owned()),
        )
        .unwrap();
        state.with_mut(|s| s.set_connection_grant(CLIENT, grant));
        assert!(matches!(
            handle(&state, CLIENT, ensure(), &root),
            CommandResult::Refused(WireRefusal::Unauthorized { .. })
        ));
        state.with(|s| {
            assert!(s.org().receipt(&ow::core_operation(&op(83))).is_some());
            assert_eq!(
                s.org()
                    .sessions()
                    .filter(|session| session.name == "narrowed")
                    .count(),
                1
            );
        });
    });
}

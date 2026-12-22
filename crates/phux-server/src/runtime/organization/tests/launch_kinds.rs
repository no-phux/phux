use super::*;

fn projection_specs() -> Vec<phux_core::LaunchSpec> {
    vec![
        phux_core::LaunchSpec::Agent(phux_core::AgentLaunch {
            provider: "test-producer".to_owned(),
            native_id: None,
        }),
        phux_core::LaunchSpec::Tree(phux_core::resource::TreeLaunch {
            target: "test-app".to_owned(),
        }),
        phux_core::LaunchSpec::Surface(phux_core::resource::SurfaceLaunch {
            target: "test-window".to_owned(),
        }),
    ]
}

fn inactive_projection(state: &SharedState, spec: phux_core::LaunchSpec) -> phux_core::Resource {
    state.with_mut(|s| {
        let (_, parent) = s.seed_session("work");
        let id = s
            .create_document(parent, spec, &phux_core::Actor::owner())
            .unwrap();
        let record = s.registry().record(id).unwrap().clone();
        s.commit_system(phux_core::Op::ActivationEnded {
            resource: record.key,
            activation: record.activation.as_ref().unwrap().id,
            state: phux_core::ExecState::Completed,
            outcome: phux_core::Outcome::Unobserved,
            diagnostic: None,
        })
        .unwrap();
        s.org().resource(&record.key).unwrap().clone()
    })
}

#[test]
fn reconciled_projections_cannot_relaunch_as_terminals() {
    run(async {
        for spec in projection_specs() {
            let state = SharedState::new();
            let before = inactive_projection(&state, spec);
            let resource = ow::resource_key(before.key).unwrap();
            let result = handle(
                &state,
                CLIENT,
                Command::ResourceRelaunch {
                    operation: op(71),
                    resource,
                    expected: Revision::new(before.revision.get()),
                },
                &CancellationToken::new(),
            );
            assert!(
                matches!(
                    result,
                    CommandResult::Refused(WireRefusal::Unsupported { .. })
                ),
                "{result:?}"
            );
            state.with(|s| {
                assert_eq!(s.org().resource(&before.key), Some(&before));
                let id = s.registry().resource_id(&before.key).unwrap();
                assert!(
                    s.resources().handle(id).is_none(),
                    "no wrong-kind engine is installed"
                );
                assert!(
                    s.org().receipt(&ow::core_operation(&op(71))).is_none(),
                    "no accepted operation is written"
                );
            });
        }
    });
}

#[test]
fn projection_relaunch_preserves_stale_revision_and_execution_refusals() {
    run(async {
        let state = SharedState::new();
        let before = inactive_projection(&state, projection_specs().remove(0));
        let resource = ow::resource_key(before.key).unwrap();
        let conflict = handle(
            &state,
            CLIENT,
            Command::ResourceRelaunch {
                operation: op(72),
                resource,
                expected: Revision::new(0),
            },
            &CancellationToken::new(),
        );
        assert!(
            matches!(
                conflict,
                CommandResult::Refused(WireRefusal::Conflict { .. })
            ),
            "{conflict:?}"
        );

        let running = SharedState::new();
        let (key, revision) = running.with_mut(|s| {
            let (_, parent) = s.seed_session("work");
            let id = s
                .create_document(
                    parent,
                    projection_specs().remove(1),
                    &phux_core::Actor::owner(),
                )
                .unwrap();
            let record = s.registry().record(id).unwrap();
            (
                ow::resource_key(record.key).unwrap(),
                Revision::new(record.revision.get()),
            )
        });
        let current = handle(
            &running,
            CLIENT,
            Command::ResourceRelaunch {
                operation: op(73),
                resource: key,
                expected: revision,
            },
            &CancellationToken::new(),
        );
        assert!(
            matches!(
                current,
                CommandResult::Refused(WireRefusal::InvalidArgument { .. })
            ),
            "{current:?}"
        );
    });
}

#[test]
fn failed_effect_settles_only_its_own_activation() {
    run(async {
        let state = SharedState::new();
        let before = inactive_projection(&state, projection_specs().remove(2));
        let commit = state.with_mut(|s| {
            s.commit(
                phux_core::Op::ResourceRelaunch {
                    resource: before.key,
                    expected: before.revision,
                    launch: None,
                },
                &phux_core::Actor::owner(),
            )
            .unwrap()
        });
        let effect = commit.applied.effects.into_iter().next().unwrap();
        super::super::effects::run_effect(&state, effect, &CancellationToken::new(), None);
        let failed = state.with(|s| s.org().resource(&before.key).unwrap().clone());
        assert_eq!(
            failed.activation.as_ref().unwrap().state,
            phux_core::ExecState::Failed
        );
        assert!(state.with(|s| {
            s.resources()
                .handle(s.registry().resource_id(&before.key).unwrap())
                .is_none()
        }));

        // The old effect cannot fail or start the next activation.
        let next = state.with_mut(|s| {
            s.commit(
                phux_core::Op::ResourceRelaunch {
                    resource: before.key,
                    expected: failed.revision,
                    launch: None,
                },
                &phux_core::Actor::owner(),
            )
            .unwrap()
        });
        let before_stale = state.with(|s| s.org().resource(&before.key).unwrap().clone());
        let old = phux_core::Effect::Launch {
            resource: before.key,
            activation: failed.activation.unwrap().id,
            spec: before.launch.unwrap(),
        };
        super::super::effects::run_effect(&state, old, &CancellationToken::new(), None);
        assert_eq!(
            state.with(|s| s.org().resource(&before.key).unwrap().clone()),
            before_stale
        );
        assert_eq!(next.applied.effects.len(), 1);
    });
}

#[test]
fn existing_launch_receipt_replays_even_when_the_kind_no_longer_supports_launch() {
    run(async {
        let state = SharedState::new();
        let before = inactive_projection(&state, projection_specs().remove(0));
        let operation = op(74);
        let commit = state.with_mut(|s| {
            s.commit_command_from(
                &phux_core::Command {
                    operation: ow::core_operation(&operation),
                    op: phux_core::Op::ResourceRelaunch {
                        resource: before.key,
                        expected: before.revision,
                        launch: None,
                    },
                },
                &phux_core::Actor::owner(),
                Some(CLIENT),
            )
            .unwrap()
        });
        super::super::effects::run_effect(
            &state,
            commit.applied.effects.into_iter().next().unwrap(),
            &CancellationToken::new(),
            None,
        );
        let after_failure = state.with(|s| s.org().resource(&before.key).unwrap().clone());
        let result = handle(
            &state,
            CLIENT,
            Command::ResourceRelaunch {
                operation,
                resource: ow::resource_key(before.key).unwrap(),
                expected: Revision::new(before.revision.get()),
            },
            &CancellationToken::new(),
        );
        assert!(
            matches!(result, CommandResult::Accepted { operation: replay } if replay == operation),
            "{result:?}"
        );
        assert_eq!(
            state.with(|s| s.org().resource(&before.key).unwrap().clone()),
            after_failure
        );
        assert!(state.with(|s| {
            s.resources()
                .handle(s.registry().resource_id(&before.key).unwrap())
                .is_none()
        }));
    });
}

#[test]
fn admitted_relaunch_retains_the_exact_recipe_without_retranslation() {
    run(async {
        let state = SharedState::new();
        let (resource, expected) = state.with_mut(|s| {
            s.set_connection_grant(CLIENT, crate::policy::ConnectionGrant::owner());
            let session = s.seed_empty_session("approved").unwrap();
            let created = s
                .commit(
                    phux_core::Op::ResourceCreate {
                        session: s.registry().session_key(session),
                        resource: phux_core::NewResource {
                            kind: phux_core::ResourceKind::Terminal,
                            name: None,
                            launch: Some(phux_core::LaunchSpec::Terminal(
                                phux_core::TerminalLaunch::default(),
                            )),
                            on_exit: phux_core::ExitPolicy::Retain,
                            parent: None,
                            launch_mode: phux_core::LaunchMode::Deferred,
                        },
                        placement: None,
                    },
                    &phux_core::Actor::owner(),
                )
                .unwrap();
            let phux_core::Reply::Ok { created, .. } = created.applied.reply else {
                panic!("resource creation");
            };
            let key = created.resource.unwrap();
            (key, s.org().resource(&key).unwrap().revision)
        });
        let exact = phux_core::LaunchSpec::Terminal(phux_core::TerminalLaunch {
            argv: vec!["approved-exact-program".to_owned(), "--exact".to_owned()],
            ..phux_core::TerminalLaunch::default()
        });
        let command = phux_core::Command {
            operation: ow::core_operation(&op(90)),
            op: phux_core::Op::ResourceRelaunch {
                resource,
                expected,
                launch: Some(exact),
            },
        };
        let root = CancellationToken::new();
        root.cancel(); // Inspect admission without attempting an external program.
        let answer =
            crate::state::org_operation::relaunch_admitted(&state, CLIENT, command.clone(), &root);
        assert!(matches!(answer, CommandResult::Accepted { .. }));
        let revision = state.with(|s| {
            assert_eq!(s.org().receipt(&command.operation).unwrap().op, command.op);
            s.org().resource(&resource).unwrap().revision
        });
        let replay =
            crate::state::org_operation::relaunch_admitted(&state, CLIENT, command.clone(), &root);
        assert_eq!(replay, answer);
        state.with(|s| {
            assert_eq!(s.org().resource(&resource).unwrap().revision, revision);
            assert_eq!(s.org().receipt(&command.operation).unwrap().op, command.op);
        });
    });
}

/// A placed create (`phux spawn --target`) starts at the size of the view
/// in use, not 80x24 (#2964). A tile-sizing view votes no viewport, so the
/// largest tile it sized stands in, even against a later attach.
#[test]
fn an_immediate_create_takes_the_size_of_the_view_in_use() {
    use phux_protocol::wire::frame::{LaunchMode, ViewportInfo};

    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let (desk, phone) = (ClientId(11), ClientId(12));
        let session = state.with_mut(|s| {
            let (session, seed) = s.seed_session("work");
            let tab = s.add_pane_to_session(session)?;
            for (client, viewport) in [(desk, (0, 0)), (phone, (60, 20))] {
                s.clients_mut()
                    .set_peer_identity(client, crate::runtime::test_support::owner_peer());
                let (out, _) = tokio::sync::mpsc::channel(8);
                assert!(s.attach_default_caps(client, "work", out).is_ok());
                s.set_client_viewport(client, ViewportInfo::new(viewport.0, viewport.1));
            }
            s.note_explicit_size(desk, seed, (89, 48), None);
            s.note_explicit_size(desk, tab, (180, 48), None);
            assert!(!s.note_client_activity(desk), "`smallest` refits nothing");
            ow::session_key(s.registry().session_key(session)?)
        });
        let Some(session) = session else {
            panic!("a seeded session")
        };
        let create = Command::ResourceCreate {
            placement: None,
            operation: op(1),
            session,
            kind: phux_protocol::ids::ResourceKind::Terminal,
            launch: Some(Box::new(LaunchSpec::new(vec!["sh".to_owned()]))),
            name: None,
            on_exit: phux_protocol::wire::frame::ExitPolicy::Remove,
            launch_mode: LaunchMode::Immediate,
            retain_secs: None,
        };
        let resource = committed(handle(&state, CLIENT, create, &root)).resource;
        let dims = state.with(|s| {
            let key = phux_core::ResourceKey::from_bytes(*resource?.as_bytes());
            Some(s.registry().terminal(s.registry().resource_id(&key)?)?.dims)
        });
        assert_eq!(dims, Some((180, 48)), "the desk was used last");
    });
}

/// A session created with a start size seeds its Terminal at that grid, not
/// 80x24: nobody views a session that does not exist yet, so the creator
/// says how large its window is. A degenerate size is no size, and none is
/// larger than a window's.
#[test]
fn a_created_session_starts_at_the_size_its_creator_gave() {
    run(async {
        let state = crate::runtime::apps::terminal::test_support::terminal_state();
        let root = CancellationToken::new();
        let seeded = |n: u8, name: &str, size: Option<(u16, u16)>| {
            let create = Command::SessionCreate {
                operation: op(n),
                name: name.to_owned(),
                lifetime: phux_protocol::wire::frame::SessionLifetime::Ephemeral,
                attrs: Vec::new(),
                launch: Some(Box::new(
                    LaunchSpec::new(vec!["sh".to_owned()]).with_size(size),
                )),
            };
            let resource = committed(handle(&state, CLIENT, create, &root)).resource;
            state.with(|s| {
                let key = phux_core::ResourceKey::from_bytes(*resource?.as_bytes());
                Some(s.registry().terminal(s.registry().resource_id(&key)?)?.dims)
            })
        };
        assert_eq!(seeded(1, "sized", Some((213, 57))), Some((213, 57)));
        let headless = crate::state::HEADLESS_TERMINAL_DIMS;
        assert_eq!(seeded(2, "plain", None), Some(headless));
        assert_eq!(seeded(3, "flat", Some((0, 40))), Some(headless));
        let most = crate::org_wire::START_SIZE_MAX;
        assert_eq!(
            seeded(4, "vast", Some((u16::MAX, 40))),
            Some((most, 40)),
            "a size no window has is bounded before it is stored"
        );
    });
}

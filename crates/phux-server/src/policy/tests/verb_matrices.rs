fn question_samples(world: &World) -> [FrameKind; 4] {
    use phux_protocol::ids::AuthorityId;
    use phux_protocol::native_agent::questions::{
        QuestionOperationId, QuestionRef, QuestionTarget, RespondQuestion,
    };
    use phux_protocol::native_agent::{NativeRequest, NativeRequestPayload};

    let authority = AuthorityId::new(*world.state.org().authority().id.as_bytes()).unwrap();
    let resource = world.org.resource;
    let question = QuestionRef {
        authority,
        conversation: resource,
        activation: "activation".into(),
        id: "callback".into(),
        revision: "1".repeat(64),
    };
    let operation_id = QuestionOperationId::new(1).unwrap();
    [
        NativeRequest::CurrentQuestions {
            target: QuestionTarget::Handle { resource: world.alpha.clone() },
        },
        NativeRequest::CurrentQuestions {
            target: QuestionTarget::Key { authority, resource },
        },
        NativeRequest::RespondQuestion {
            answer: RespondQuestion {
                operation_id,
                question: question.clone(),
                response: serde_json::json!({"confirmed": false}),
            },
        },
        NativeRequest::QuestionReceipt { operation_id, question },
    ]
    .map(|request| command(Command::NativeAgent {
        request: NativeRequestPayload::new(request).unwrap(),
    }))
}

fn question_rows(world: &World) -> [Row; 4] {
    let [handle, keyed, respond, receipt] = question_samples(world);
    let alpha = local_id(&world.alpha);
    let beta = local_id(&world.beta);
    let resource = world.org.resource;
    [
        row(handle, &[&[&format!("observe@terminal:{alpha}")]], &[&[&format!("observe@terminal:{beta}")]]),
        row(keyed, &[&[&format!("observe@resource:{resource}")]], &[&[&format!("observe@terminal:{beta}")]]),
        row(respond, &[&[&format!("observe,input@resource:{resource}")]], &[&[&format!("observe,input@terminal:{beta}")]]),
        row(receipt, &[&[&format!("observe@resource:{resource}")]], &[&[&format!("observe@terminal:{beta}")]]),
    ]
}

fn native_samples(world: &World, agent: &WireResourceId) -> [FrameKind; 5] {
    use phux_protocol::native_agent::{
        NativeCommand, NativeIntent, NativeRequest, NativeRequestPayload, SpawnNativeAgent,
    };
    [
        command(Command::NativeAgent {
            request: NativeRequestPayload::new(NativeRequest::Spawn {
                spec: SpawnNativeAgent {
                    session: "alpha".into(),
                    backend: "acp".into(),
                    provider: "omp".into(),
                    command: vec!["omp".into(), "--mode".into(), "rpc-ui".into()],
                    cwd: None,
                    env: std::collections::BTreeMap::default(),
                    native_id: None,
                    guardian: None,
                    guardian_key: None,
                    guardian_expected: None,
                },
            })
            .unwrap(),
        }),
        command(Command::NativeAgent {
            request: NativeRequestPayload::new(NativeRequest::Command {
                agent_session_id: agent.clone(),
                command: NativeCommand {
                    operation_id: 1,
                    activation: "activation".into(),
                    intent: NativeIntent::Prompt {
                        text: "human prompt".into(),
                    },
                },
            })
            .unwrap(),
        }),
        command(Command::NativeAgent {
            request: NativeRequestPayload::new(NativeRequest::Register {
                agent_session_id: agent.clone(),
                activation: "activation".into(),
                binding_proof: "proof".into(),
            })
            .unwrap(),
        }),
        command(Command::NativeAgent {
            request: NativeRequestPayload::new(NativeRequest::ListIntegrations {}).unwrap(),
        }),
        command(Command::NativeAgent {
            request: NativeRequestPayload::new(NativeRequest::LaunchIntegration {
                integration: "opencode".into(),
                session: world.org.session,
                cwd: "/workspace".into(),
            })
            .unwrap(),
        }),
    ]
}

#[test]
fn native_launch_requires_all_three_verbs_on_the_exact_keyed_session() {
    use phux_protocol::native_agent::{NativeRequest, NativeRequestPayload};
    let world = world();
    let launch = |session| Command::NativeAgent {
        request: NativeRequestPayload::new(NativeRequest::LaunchIntegration {
            integration: "opencode".into(),
            session,
            cwd: "/workspace".into(),
        })
        .unwrap(),
    };
    let group = world.alpha_group;
    for verbs in [
        "create",
        "bind",
        "input",
        "create,bind",
        "create,input",
        "bind,input",
    ] {
        assert!(!admits_command(
            &world,
            &scoped(&[&format!("{verbs}@group:{group}")]),
            launch(world.org.session)
        ));
    }
    let grant = scoped(&[&format!("create,bind,input@group:{group}")]);
    assert!(admits_command(&world, &grant, launch(world.org.session)));
    assert!(!admits_command(
        &world,
        &grant,
        launch(world.org.other_session)
    ));
    assert!(!admits_command(
        &world,
        &grant,
        launch(phux_protocol::ids::SessionKey::new([0xab; 16]).unwrap())
    ));
}

#[test]
fn native_launch_viewer_is_denied_even_with_owner_authority() {
    use phux_protocol::native_agent::{NativeRequest, NativeRequestPayload};
    let mut world = world();
    world
        .state
        .set_connection_grant(CLIENT, ConnectionGrant::owner());
    world.state.set_attached_viewer(CLIENT, true);
    let launch = Command::NativeAgent {
        request: NativeRequestPayload::new(NativeRequest::LaunchIntegration {
            integration: "opencode".into(),
            session: world.org.session,
            cwd: "/workspace".into(),
        })
        .unwrap(),
    };
    assert!(super::authorize_command(&world.state, CLIENT, &launch).is_err());
}

/// `DELEGATE_AGENT` on `alpha`, then `REVOKE_DELEGATION` (ADR-0163).
fn delegation_samples(world: &World) -> Vec<FrameKind> {
    let op = phux_protocol::ids::OperationId::new([6; 16]).unwrap();
    vec![
        command(Command::DelegateAgent {
            operation: op,
            session: world.org.session,
            ttl_secs: 0,
        }),
        command(Command::RevokeDelegation {
            operation: op,
            credential_id: "delegated:00".to_owned(),
        }),
    ]
}

/// Raw archived relaunch review: `PREPARE_RELAUNCH`, then `APPROVE_RELAUNCH`
/// of `alpha`'s record.
fn relaunch_samples(world: &World) -> [FrameKind; 2] {
    use phux_protocol::ids::{OperationId, Revision};
    use phux_protocol::native_agent::relaunch::RelaunchApproval;
    use phux_protocol::native_agent::{NativeRequest, NativeRequestPayload};
    let (operation, resource) = (OperationId::new([7; 16]).unwrap(), world.org.resource);
    let expected = Revision::new(1);
    let approval = RelaunchApproval {
        instance: [1; 16],
        operation,
        resource,
        expected,
        activation: serde_json::Value::Null,
        recipe: serde_json::json!({"terminal": {"argv": ["sh"]}}),
        execution: serde_json::json!({"terminal": {"argv": ["sh"]}}),
    };
    [
        NativeRequest::PrepareRelaunch {
            operation,
            resource,
            expected,
        },
        NativeRequest::ApproveRelaunch { approval },
    ]
    .map(|request| {
        command(Command::NativeAgent {
            request: NativeRequestPayload::new(request).unwrap(),
        })
    })
}

/// Owner-socket only: no scoped grant, not even `*@global`, mints or
/// withdraws a delegation or reviews and approves a raw archived recipe.
fn owner_socket_rows(world: &World) -> Vec<Row> {
    use phux_protocol::ids::{ActivationId, OperationId, ServerInstance};
    let stop = OperationId::new([5; 16]).map(|operation| {
        command(Command::ProcessStop {
            operation,
            resource: world.org.resource,
            activation: ActivationId::new(1),
            instance: ServerInstance::new([1; 16]),
        })
    });
    assert!(stop.is_some(), "nonzero process stop operation id rejected");
    delegation_samples(world)
        .into_iter()
        .chain(relaunch_samples(world))
        .chain(stop)
        .map(|frame| row(frame, &[], &[&["*@global"]]))
        .collect()
}

/// One sample per organization command, naming `alpha`'s records.
#[allow(
    clippy::too_many_lines,
    reason = "one literal per command, kept as one flat table"
)]
fn organization_samples(world: &World, t: &WireResourceId) -> Vec<FrameKind> {
    use phux_protocol::ids::{ActivationId, OperationId, Revision, ServerInstance};
    use phux_protocol::wire::frame::{
        ArrangementDoc, CreatePlacement, ExitPolicy, LiveTarget, MoveItem, OrgFilter, SessionLifetime,
        TerminateMode,
    };
    let k = &world.org;
    let op = OperationId::new([5; 16]).unwrap();
    let rev = Revision::new(1);
    vec![
        command(Command::GetOrganization {
            filter: OrgFilter::All,
            page_size: 0,
            cursor: None,
        }),
        command(Command::SessionCreate {
            operation: op,
            name: "new".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Vec::new(),
            launch: None,
        }),
        command(Command::SessionEnsure {
            operation: op,
            name: "new".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Vec::new(),
            launch: None,
        }),
        command(Command::SessionRename {
            operation: op,
            session: k.session,
            name: "renamed".to_owned(),
        }),
        command(Command::SessionDelete {
            operation: op,
            session: k.session,
        }),
        command(Command::ResourceCreate {
            placement: None,
            operation: op,
            session: k.session,
            kind: phux_protocol::ids::ResourceKind::Terminal,
            launch: None,
            name: None,
            on_exit: ExitPolicy::Remove,
            launch_mode: phux_protocol::wire::frame::LaunchMode::Immediate,
            retain_secs: None,
        }),
        command(Command::ResourceMove {
            operation: op,
            resource: k.resource,
            from: k.session,
            from_expected: rev,
            to: k.other_session,
            to_expected: rev,
        }),
        command(Command::ResourceMoveMany {
            operation: op,
            items: vec![MoveItem {
                resource: k.resource,
                from: k.session,
                from_expected: rev,
            }],
            to: k.other_session,
            to_expected: rev,
        }),
        command(Command::ResourceRename {
            operation: op,
            resource: k.resource,
            name: None,
        }),
        command(Command::ResourceTerminate {
            operation: op,
            target: LiveTarget {
                resource: t.clone(),
                instance: ServerInstance::new([0; 16]),
                activation: ActivationId::new(1),
            },
            mode: TerminateMode::Graceful,
        }),
        command(Command::ResourceRemove {
            operation: op,
            resource: k.resource,
        }),
        command(Command::ResourceRelaunch {
            operation: op,
            resource: k.resource,
            expected: rev,
        }),
        command(Command::OrganizationUndo {
            operation: op,
            undo: k.operation,
            expected: Vec::new(),
        }),
        command(Command::ArrangementGet {
            arrangement: k.arrangement,
        }),
        command(Command::ArrangementReplace {
            operation: op,
            arrangement: k.arrangement,
            expected: rev,
            document: ArrangementDoc::default(),
            slot_tabs: false,
        }),
        command(Command::SessionSetProject {
            operation: op,
            session: k.session,
            project: Some("phux".to_owned()),
        }),
        command(Command::GetCreation {
            operation: op,
            session: k.session,
        }),
        command(Command::ResourceCreate {
            placement: Some(Box::new(CreatePlacement::NewGroup)),
            operation: op,
            session: k.session,
            kind: phux_protocol::ids::ResourceKind::Terminal,
            launch: None,
            name: None,
            on_exit: ExitPolicy::Retain,
            launch_mode: phux_protocol::wire::frame::LaunchMode::Immediate,
            retain_secs: None,
        }),
    ]
}

/// What a grant of only `verb`, at Global, must decide for `frame`,
/// read from the classifier's own row.
fn expected(frame: &FrameKind, verb: Verb) -> bool {
    let rule = frame_rule(frame);
    match rule.requirement {
        Requirement::Verbs(verbs) => {
            verbs == Verbs::of(&[verb])
                && !rule.subject.requires_owner_uds()
                // Only a control selector reaches document input.
                && rule.subject != phux_protocol::kinds::Subject::ControlledDocument
        }
        Requirement::Exempt(Exemption::Liveness | Exemption::Cleanup | Exemption::SelfRead) => true,
        Requirement::Exempt(Exemption::Handshake) | Requirement::Nested | Requirement::Deny => {
            false
        }
    }
}

/// Rows no decodable client message can reach: the envelope row itself, and
/// allocations the codec does not decode.
const UNREACHABLE: [&str; 6] = [
    "`COMMAND`",
    "`SUBSCRIBE` (unallocated)",
    "`SPAWN` (unallocated)",
    "`RESIZE_TERMINAL` (unallocated)",
    "`RUN_HOOK` (unallocated)",
    "Unknown, retired, or otherwise unclassified command tag",
];

fn verb_only_connection_matrix(verb: Verb) {
    let mut world = world();
    let name = phux_protocol::scope::verb_name(verb);
    let grant = scoped(&[&format!("{name}@global")]);
    let samples = samples(&mut world);
    for frame in &samples {
        assert_eq!(
            admits(&world, &grant, frame),
            expected(frame, verb),
            "{name}-only grant on `{}`: {frame:?}",
            frame_rule(frame).case
        );
    }
    let hit: Vec<&str> = samples.iter().map(|frame| frame_rule(frame).case).collect();
    for rule in FRAME_RULES.iter().chain(COMMAND_RULES.iter()) {
        assert!(
            hit.contains(&rule.case) || UNREACHABLE.contains(&rule.case),
            "no sample reaches `{}`",
            rule.case
        );
    }
}

#[test]
fn each_single_verb_grant_admits_exactly_its_rows() {
    for verb in [
        Verb::Inventory,
        Verb::Observe,
        Verb::Create,
        Verb::Bind,
        Verb::Input,
        Verb::Signal,
    ] {
        verb_only_connection_matrix(verb);
    }
}

#[test]
fn the_owner_grant_admits_every_sample() {
    let mut world = world();
    let owner = ConnectionGrant::owner();
    for frame in &samples(&mut world) {
        assert!(admits(&world, &owner, frame), "{frame:?}");
    }
}

/// Pairing is full terminal-endpoint control, not the owner's socket. Its
/// spelled-out default must match all verbs without admitting owner-only rows.
#[test]
fn paired_device_default_matches_all_scoped_verbs_on_every_sample() {
    let mut world = world();
    let paired = scoped(&[crate::workload::PAIRED_DEVICE_SCOPE]);
    let all = scoped(&["*@global"]);
    for frame in &samples(&mut world) {
        assert_eq!(
            admits(&world, &paired, frame),
            admits(&world, &all, frame),
            "{frame:?}"
        );
    }
}

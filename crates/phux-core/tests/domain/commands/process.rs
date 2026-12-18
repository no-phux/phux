//! Headless execution shares the activation ledger without creating a pane.
use super::*;
use phux_core::{CreatePlacement, LaunchSpec, ProcessLaunch, Resource};

fn process() -> NewResource {
    NewResource {
        kind: ResourceKind::Process,
        launch: Some(LaunchSpec::Process(ProcessLaunch {
            argv: vec!["worker".into(), String::new()],
            cwd: Some("/repo".into()),
            env: vec![("TOKEN".into(), "private-value".into())],
        })),
        ..job()
    }
}

#[test]
fn process_is_a_headless_root_with_a_durable_outcome() {
    let mut h = Harness::new();
    let spec = process();
    let applied = h
        .run(create(
            "batch",
            SessionLifetime::Persistent,
            Some(spec.clone()),
        ))
        .unwrap();
    let (session, resource) = created(&applied);
    let resource = resource.unwrap();
    let session = h.session(session.unwrap());
    assert_eq!(session.members, [resource]);
    assert!(session.recent.is_none());
    assert!(
        h.reg
            .org()
            .arrangement(&session.arrangement.unwrap())
            .unwrap()
            .groups
            .is_empty()
    );
    assert_eq!(h.reg.terminal_count(), 0);
    assert!(
        h.reg
            .terminal(h.reg.resource_id(&resource).unwrap())
            .is_none()
    );
    assert!(
        matches!(applied.effects.as_slice(), [Effect::Launch { spec: launch, activation, .. }]
        if Some(launch) == spec.launch.as_ref() && *activation == A1)
    );
    h.report(Op::ActivationStarted {
        resource,
        activation: A1,
        proc: None,
    })
    .unwrap();
    h.report(ended(resource, exited())).unwrap();
    let record = h.resource(resource);
    assert!(record.durable_result);
    assert_eq!(record.activation.as_ref().unwrap().outcome, Some(exited()));
    assert_eq!(record.kind.as_str(), "process");
    let json = serde_json::to_value(&record).unwrap();
    assert_eq!(json["kind"], "process");
    assert_eq!(json["launch"]["process"]["argv"][0], "worker");
    assert_eq!(serde_json::from_value::<Resource>(json).unwrap(), record);
    let restart = h
        .run(Op::ResourceRelaunch {
            resource,
            expected: record.revision,
            launch: None,
        })
        .unwrap();
    assert!(
        matches!(restart.effects.as_slice(), [Effect::Launch { activation, spec: launch, .. }]
        if *activation == A1.next() && Some(launch) == spec.launch.as_ref())
    );
}

#[test]
fn replacing_an_arrangement_cannot_give_a_process_a_pane() {
    let mut h = Harness::new();
    let session = h.create_session("batch", SessionLifetime::Persistent);
    let resource = h.create_resource(session, process());
    let key = h.session(session).arrangement.unwrap();
    let expected = h.reg.org().arrangement(&key).unwrap().revision;
    let group = Group {
        id: [1; 16],
        name: None,
        locked: false,
        tree: LayoutNode::Leaf(EntryRef::member([2; 16], resource)),
    };
    assert!(matches!(
        h.run(Op::ArrangementReplace {
            owner: ArrangementOwner::Session(session),
            expected,
            groups: vec![group],
            slot_tabs: true,
        }),
        Err(Refusal::InvalidArgument {
            field: "groups",
            ..
        })
    ));
}

#[test]
fn process_receipt_redacts_environment_and_deduplicates_retries() {
    let mut h = Harness::new();
    let operation = h.next_op();
    let mut op = Op::ResourceCreate {
        session: None,
        resource: process(),
        placement: None,
    };
    let result = h.run_op(operation, op.clone()).unwrap();
    let receipt = serde_json::to_string(&result.transition.receipt.unwrap()).unwrap();
    assert!(!receipt.contains("private-value"));
    assert!(receipt.contains("sha256:"));
    assert!(h.run_op(operation, op.clone()).unwrap().replayed);
    let Op::ResourceCreate { resource, .. } = &mut op else {
        unreachable!()
    };
    let Some(LaunchSpec::Process(launch)) = &mut resource.launch else {
        unreachable!()
    };
    launch.env[0].1 = "changed".into();
    assert_eq!(
        h.run_op(operation, op).err(),
        Some(Refusal::DuplicateOperation)
    );
}

#[test]
fn process_requires_an_explicit_program_at_every_launch_boundary() {
    let mut h = Harness::new();
    let resource = h.create_resource(h.inbox(), process());
    for launch in [None, shell().launch] {
        assert!(matches!(
            h.create(
                None,
                NewResource {
                    launch,
                    ..process()
                },
                None
            ),
            Err(Refusal::InvalidArgument {
                field: "launch",
                ..
            })
        ));
    }
    let parented = NewResource {
        parent: Some(resource),
        ..process()
    };
    assert!(matches!(
        h.create(None, parented, None),
        Err(Refusal::InvalidArgument {
            field: "parent",
            ..
        })
    ));
    assert!(matches!(
        h.create(None, process(), Some(CreatePlacement::NewGroup)),
        Err(Refusal::InvalidArgument {
            field: "placement",
            ..
        })
    ));
    let invalid = LaunchSpec::Process(ProcessLaunch {
        argv: vec![],
        cwd: None,
        env: vec![],
    });
    let deferred = NewResource {
        launch: Some(invalid.clone()),
        launch_mode: LaunchMode::Deferred,
        ..process()
    };
    assert!(matches!(
        h.create(None, deferred, None),
        Err(Refusal::InvalidArgument { field: "argv", .. })
    ));
    assert!(matches!(
        h.report(Op::ResourceLaunchReported {
            resource,
            activation: A1,
            launch: invalid
        }),
        Err(Refusal::InvalidArgument { field: "argv", .. })
    ));
    h.report(ended(resource, exited())).unwrap();
    let blank = serde_json::from_str(r#"{"process":{"argv":[""]}}"#).unwrap();
    assert!(matches!(
        h.run(Op::ResourceRelaunch {
            resource,
            expected: h.resource(resource).revision,
            launch: Some(blank)
        }),
        Err(Refusal::InvalidArgument { field: "argv", .. })
    ));
}

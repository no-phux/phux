use super::*;

fn create_run() -> Command {
    Command::CreateRun {
        objective_id: ObjectiveId::parse(&"01".repeat(16)).expect("objective"),
        run_id: RunId::parse(&"02".repeat(16)).expect("run"),
        attempt: 1,
    }
}

fn revision(value: u64) -> ObjectRevision {
    ObjectRevision::new(value).expect("revision")
}

#[test]
fn digest_is_stable_and_excludes_guard_and_operation_id() {
    let command = create_run();
    let first = operation_digest(&command, &[]).expect("digest");
    let second = operation_digest(&command, &[]).expect("digest");
    assert_eq!(first, second);
    let object = Command::CreateObjective {
        objective_id: ObjectiveId::parse(&"03".repeat(16)).expect("objective"),
        document_schema: 1,
        document: "title".to_owned(),
    };
    assert_ne!(operation_digest(&object, &[]).expect("digest"), first);
    // The envelope's ids are not digest inputs.
    let envelope = CommandEnvelope {
        operation_id: OperationId::generate().expect("operation"),
        principal: Principal::generate().expect("principal"),
        command: command.clone(),
        preconditions: Vec::new(),
    };
    let other = CommandEnvelope {
        operation_id: OperationId::generate().expect("operation"),
        principal: Principal::generate().expect("principal"),
        command,
        preconditions: Vec::new(),
    };
    assert_eq!(
        operation_digest(&envelope.command, &envelope.preconditions).expect("digest"),
        operation_digest(&other.command, &other.preconditions).expect("digest")
    );
    assert_eq!(
        format!("{first:?}").len(),
        "OperationDigest(".len() + 64 + 1
    );
    assert_eq!(
        OperationDigest::from_slice(first.as_bytes()).expect("bytes"),
        first
    );
}

#[test]
fn digest_covers_preconditions_in_order_independent_form() {
    let command = create_run();
    let one = Precondition {
        object: ObjectiveId::parse(&"01".repeat(16))
            .expect("objective")
            .into(),
        expected_revision: revision(1),
    };
    let two = Precondition {
        object: RunId::parse(&"02".repeat(16)).expect("run").into(),
        expected_revision: revision(2),
    };
    let base = operation_digest(&command, &[one]).expect("digest");
    assert_eq!(operation_digest(&command, &[one]).expect("digest"), base);
    assert_ne!(operation_digest(&command, &[two]).expect("digest"), base);
    assert_ne!(
        operation_digest(&command, &[one, two]).expect("digest"),
        base
    );
    assert_eq!(
        operation_digest(&command, &[one, two]).expect("digest"),
        operation_digest(&command, &[two, one]).expect("digest"),
        "reordered preconditions share a digest"
    );
    let duplicate = matches!(
        operation_digest(&command, &[one, one]),
        Err(crate::error::Error::DuplicatePrecondition { .. })
    );
    assert!(duplicate, "duplicate object refs are malformed");
    let changed = Precondition {
        expected_revision: revision(2),
        ..one
    };
    assert_ne!(
        operation_digest(&command, &[changed]).expect("digest"),
        base
    );
}

#[test]
fn digest_covers_kind_and_payload_content() {
    let binding_id = BindingId::parse(&"04".repeat(16)).expect("binding");
    let session = crate::id::WorkSessionId::parse(&"05".repeat(16)).expect("session");
    let reference = BindingRef {
        owner_authority_fingerprint: [7; 32],
        owner_incarnation: IncarnationId::parse(&"06".repeat(16)).expect("incarnation"),
        resource_id: "l1/terminal/1".to_owned(),
    };
    let open = Command::OpenBinding {
        work_session_id: session,
        binding_id,
        reference: reference.clone(),
    };
    let other_reference = Command::OpenBinding {
        work_session_id: session,
        binding_id,
        reference: BindingRef {
            resource_id: "l1/terminal/2".to_owned(),
            ..reference
        },
    };
    assert_ne!(
        operation_digest(&open, &[]).expect("digest"),
        operation_digest(&other_reference, &[]).expect("digest")
    );
    let change = Command::ChangeRetention {
        policy: RetentionPolicy {
            operation_result_secs: 60,
            event_bytes: 64,
            artifact_bytes: 128,
        },
    };
    let changed = Command::ChangeRetention {
        policy: RetentionPolicy {
            operation_result_secs: 61,
            event_bytes: 64,
            artifact_bytes: 128,
        },
    };
    assert_ne!(
        operation_digest(&change, &[]).expect("digest"),
        operation_digest(&changed, &[]).expect("digest")
    );
    assert_eq!(ObjectKind::from_code(4).expect("code"), ObjectKind::Binding);
    assert!(ObjectKind::from_code(99).is_err());
}

#[test]
fn malformed_commands_are_refused_before_digesting() {
    assert!(
        operation_digest(
            &Command::CreateObjective {
                objective_id: ObjectiveId::generate().expect("objective"),
                document_schema: 2,
                document: String::new(),
            },
            &[]
        )
        .is_err()
    );
    assert!(
        operation_digest(
            &Command::AddSignal {
                work_session_id: crate::id::WorkSessionId::generate().expect("session"),
                signal_id: crate::id::SignalId::generate().expect("signal"),
                kind: crate::command::SignalKind::Policy,
                message: String::new(),
            },
            &[]
        )
        .is_err()
    );
    let too_many: Vec<Precondition> = (0..65)
        .map(|index| {
            let mut id = [0_u8; 16];
            id[15] = u8::try_from(index + 1).unwrap_or(1);
            Precondition {
                object: super::ObjectRef::new(ObjectKind::Objective, id).expect("object"),
                expected_revision: revision(1),
            }
        })
        .collect();
    assert!(matches!(
        operation_digest(&create_run(), &too_many),
        Err(crate::error::Error::LimitExceeded { .. })
    ));
}

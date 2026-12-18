use super::*;

fn create_run() -> Result<Command, Error> {
    Ok(Command::CreateRun {
        objective_id: ObjectiveId::parse(&"01".repeat(16))?,
        run_id: RunId::parse(&"02".repeat(16))?,
        attempt: 1,
    })
}

fn envelope(command: Command, preconditions: Vec<Precondition>) -> Result<CommandEnvelope, Error> {
    Ok(CommandEnvelope {
        operation_id: OperationId::generate()?,
        principal: Principal::generate()?,
        command,
        preconditions,
    })
}

#[test]
fn digest_is_stable_and_excludes_guard_and_operation_id() -> Result<(), Error> {
    let command = create_run()?;
    let first = operation_digest(&command, &[])?;
    let second = operation_digest(&command, &[])?;
    assert_eq!(first, second);
    let object = Command::CreateObjective {
        objective_id: ObjectiveId::parse(&"03".repeat(16))?,
        document_schema: 1,
        document: "title".to_owned(),
    };
    assert_ne!(operation_digest(&object, &[])?, first);
    // The envelope's ids are not digest inputs.
    for _ in 0..2 {
        let (_, digest) = envelope(command.clone(), Vec::new())?.prepare()?;
        assert_eq!(digest, first);
    }
    assert_eq!(
        format!("{first:?}").len(),
        "OperationDigest(".len() + 64 + 1
    );
    assert_eq!(OperationDigest::from_slice(first.as_bytes())?, first);
    Ok(())
}

fn preconditions() -> Result<[Precondition; 2], Error> {
    let one = Precondition {
        object: ObjectiveId::parse(&"01".repeat(16))?.into(),
        expected_revision: ObjectRevision::new(1)?,
    };
    let two = Precondition {
        object: RunId::parse(&"02".repeat(16))?.into(),
        expected_revision: ObjectRevision::new(2)?,
    };
    Ok([one, two])
}

#[test]
fn digest_covers_preconditions_in_order_independent_form() -> Result<(), Error> {
    let command = create_run()?;
    let digest = |conditions: &[Precondition]| operation_digest(&command, conditions);
    let [one, two] = preconditions()?;
    let base = digest(&[one])?;
    assert_eq!(digest(&[one])?, base);
    assert_ne!(digest(&[two])?, base);
    let both = digest(&[one, two])?;
    assert_ne!(both, base);
    assert_eq!(
        both,
        digest(&[two, one])?,
        "reordered preconditions share a digest"
    );
    let duplicate = matches!(
        digest(&[one, one]),
        Err(crate::error::Error::DuplicatePrecondition { .. })
    );
    assert!(duplicate, "duplicate object refs are malformed");
    let changed = Precondition {
        expected_revision: two.expected_revision,
        ..one
    };
    assert_ne!(digest(&[changed])?, base);
    Ok(())
}

#[test]
fn admission_checks_revisions_in_digest_order() -> Result<(), Error> {
    let [one, two] = preconditions()?;
    let command = create_run()?;
    let expected = operation_digest(&command, &[one, two])?;
    let (prepared, digest) = envelope(command, vec![two, one])?.prepare()?;
    assert_eq!(prepared.preconditions, [one, two]);
    assert_eq!(digest, expected);
    Ok(())
}

#[test]
fn digest_covers_kind_and_payload_content() -> Result<(), Error> {
    let binding_id = BindingId::parse(&"04".repeat(16))?;
    let session = crate::id::WorkSessionId::parse(&"05".repeat(16))?;
    let reference = BindingRef {
        owner_authority_fingerprint: [7; 32],
        owner_incarnation: IncarnationId::parse(&"06".repeat(16))?,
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
        operation_digest(&open, &[])?,
        operation_digest(&other_reference, &[])?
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
        operation_digest(&change, &[])?,
        operation_digest(&changed, &[])?
    );
    assert_eq!(ObjectKind::from_code(4)?, ObjectKind::Binding);
    assert!(ObjectKind::from_code(99).is_err());
    Ok(())
}

#[test]
fn malformed_commands_are_refused_before_digesting() -> Result<(), Error> {
    assert!(
        operation_digest(
            &Command::CreateObjective {
                objective_id: ObjectiveId::generate()?,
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
                work_session_id: crate::id::WorkSessionId::generate()?,
                signal_id: crate::id::SignalId::generate()?,
                kind: crate::command::SignalKind::Policy,
                message: String::new(),
            },
            &[]
        )
        .is_err()
    );
    let mut too_many = Vec::new();
    for byte in 1_u8..=65 {
        let mut id = [0; 16];
        id[15] = byte;
        too_many.push(Precondition {
            object: ObjectRef::new(ObjectKind::Objective, id)?,
            expected_revision: ObjectRevision::new(1)?,
        });
    }
    assert!(matches!(
        operation_digest(&create_run()?, &too_many),
        Err(crate::error::Error::LimitExceeded { .. })
    ));
    Ok(())
}

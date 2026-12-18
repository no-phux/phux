use super::*;

pub(super) fn replay(
    stored: operation::StoredOperation,
    principal: &Principal,
    digest: &OperationDigest,
    operation_id: OperationId,
) -> Result<OperationResult, Error> {
    if stored.principal != *principal || stored.digest != *digest {
        return Err(Error::OperationConflict {
            operation_id: operation_id.to_hex(),
        });
    }
    stored.into_result(operation_id)
}

pub(super) fn check_preconditions(
    projection: &Projection,
    preconditions: &[Precondition],
) -> Result<(), Error> {
    for precondition in preconditions {
        let actual = projection.revision_of(&precondition.object)?;
        if actual != precondition.expected_revision {
            return Err(Error::RevisionConflict {
                object: precondition.object.kind().as_str(),
                id: precondition.object.id_hex(),
                expected: precondition.expected_revision.get(),
                actual: actual.get(),
            });
        }
    }
    Ok(())
}

pub(super) fn command_result(command: &Command) -> CommandResult {
    command
        .created_object()
        .map_or(CommandResult::None, |object| CommandResult::ObjectRef {
            object,
        })
}

/// Record a new operation and stage its projection for publication after commit.
pub(super) fn record_command(
    tx: &Transaction<'_>,
    projection: &Projection,
    guard: &AuthorityGuard,
    envelope: &CommandEnvelope,
    digest: OperationDigest,
    now: u64,
) -> Result<(OperationResult, Projection), Error> {
    let plan = plan_command(projection, &envelope.command, now)?;
    let result = command_result(&envelope.command);
    operation::admit(tx, guard, envelope, digest, now)?;
    let operation_id = envelope.operation_id;
    let events = append_plan(tx, now, envelope.principal, operation_id, &plan)?;
    let (Some(first), Some(last)) = (events.first(), events.last()) else {
        return Err(Error::Corrupt("command planned no events".to_owned()));
    };
    let first = EventCut::after(first.sequence);
    let last = EventCut::after(last.sequence);
    operation::finalize(
        tx,
        guard.coordinator_id,
        operation_id,
        &result,
        first,
        last,
        now,
    )?;
    let mut next = projection.clone();
    for event in &events {
        next.apply(event)?;
    }
    let operation = OperationResult {
        operation_id,
        command_digest: digest,
        state: OperationState::Succeeded,
        admitted_epoch: guard.authority_epoch,
        admitted_sequence: first,
        completed_sequence: last,
        outcome: OperationOutcome::Succeeded { result },
    };
    Ok((operation, next))
}

fn append_plan(
    tx: &Transaction<'_>,
    now: u64,
    principal: Principal,
    operation_id: OperationId,
    plan: &[(EventKind, EventPayload)],
) -> Result<Vec<Event>, Error> {
    let mut events = Vec::with_capacity(plan.len());
    for (kind, payload) in plan {
        events.push(event::append(
            tx,
            now,
            principal,
            operation_id,
            *kind,
            payload,
        )?);
    }
    Ok(events)
}

/// Decide the events one command appends, against the current projection.
pub(super) fn plan_command(
    projection: &Projection,
    command: &Command,
    now: u64,
) -> Result<Vec<(EventKind, EventPayload)>, Error> {
    match command {
        Command::CreateObjective {
            objective_id,
            document_schema,
            document,
        } => plan_create_objective(projection, (*objective_id, *document_schema, document), now),
        Command::CreateRun {
            objective_id,
            run_id,
            attempt,
        } => plan_create_run(projection, (*objective_id, *run_id, *attempt), now),
        Command::CreateWorkSession {
            run_id,
            work_session_id,
        } => plan_create_session(projection, (*run_id, *work_session_id), now),
        Command::OpenBinding {
            work_session_id,
            binding_id,
            reference,
        } => plan_open_binding(projection, (*work_session_id, *binding_id, reference), now),
        Command::EndBinding { binding_id, reason } => {
            plan_end_binding(projection, (*binding_id, *reason), now)
        }
        Command::AddSignal {
            work_session_id,
            signal_id,
            kind,
            message,
        } => plan_add_signal(
            projection,
            (*work_session_id, *signal_id, *kind, message),
            now,
        ),
        Command::ChangeRetention { policy } => plan_change_retention(projection, *policy, now),
    }
}

pub(super) fn plan_create_objective(
    projection: &Projection,
    (objective_id, document_schema, document): (ObjectiveId, u16, &String),
    now: u64,
) -> Result<Vec<(EventKind, EventPayload)>, Error> {
    ensure_absent(
        "objective",
        projection.objective(objective_id).is_some(),
        objective_id.to_hex(),
    )?;
    let record = ObjectiveRecord {
        id: objective_id,
        revision: ObjectRevision::ONE,
        document_schema,
        document: document.clone(),
        state: ObjectiveState::Active,
        created_at: now,
        updated_at: now,
    };
    Ok(vec![(
        EventKind::ObjectiveChanged,
        EventPayload::Objective(record),
    )])
}

pub(super) fn plan_create_run(
    projection: &Projection,
    (objective_id, run_id, attempt): (ObjectiveId, RunId, u32),
    now: u64,
) -> Result<Vec<(EventKind, EventPayload)>, Error> {
    if projection.objective(objective_id).is_none() {
        return Err(not_found(ObjectKind::Objective, objective_id.to_hex()));
    }
    ensure_absent("run", projection.run(run_id).is_some(), run_id.to_hex())?;
    let record = RunRecord {
        id: run_id,
        revision: ObjectRevision::ONE,
        objective_id,
        attempt,
        state: RunState::Running,
        created_at: now,
        updated_at: now,
    };
    Ok(vec![(EventKind::RunChanged, EventPayload::Run(record))])
}

pub(super) fn plan_create_session(
    projection: &Projection,
    (run_id, work_session_id): (RunId, WorkSessionId),
    now: u64,
) -> Result<Vec<(EventKind, EventPayload)>, Error> {
    if projection.run(run_id).is_none() {
        return Err(not_found(ObjectKind::Run, run_id.to_hex()));
    }
    ensure_absent(
        "work session",
        projection.work_session(work_session_id).is_some(),
        work_session_id.to_hex(),
    )?;
    let record = WorkSessionRecord {
        id: work_session_id,
        revision: ObjectRevision::ONE,
        run_id,
        state: WorkSessionState::Active,
        active_binding: None,
        created_at: now,
        updated_at: now,
    };
    Ok(vec![(
        EventKind::WorkSessionChanged,
        EventPayload::WorkSession(record),
    )])
}

pub(super) fn plan_add_signal(
    projection: &Projection,
    (work_session_id, signal_id, kind, message): (
        WorkSessionId,
        SignalId,
        crate::command::SignalKind,
        &String,
    ),
    now: u64,
) -> Result<Vec<(EventKind, EventPayload)>, Error> {
    if projection.work_session(work_session_id).is_none() {
        return Err(not_found(ObjectKind::WorkSession, work_session_id.to_hex()));
    }
    ensure_absent(
        "signal",
        projection.signal(signal_id).is_some(),
        signal_id.to_hex(),
    )?;
    let record = SignalRecord {
        id: signal_id,
        revision: ObjectRevision::ONE,
        work_session_id,
        kind,
        state: SignalState::Open,
        message: message.clone(),
        created_at: now,
        updated_at: now,
    };
    Ok(vec![(
        EventKind::SignalRaised,
        EventPayload::Signal(record),
    )])
}

pub(super) fn plan_change_retention(
    projection: &Projection,
    policy: crate::command::RetentionPolicy,
    now: u64,
) -> Result<Vec<(EventKind, EventPayload)>, Error> {
    let revision = match projection.retention() {
        Some(record) => record.revision.next()?,
        None => ObjectRevision::ONE,
    };
    let record = RetentionRecord {
        revision,
        policy,
        updated_at: now,
    };
    Ok(vec![(
        EventKind::RetentionChanged,
        EventPayload::Retention(record),
    )])
}

pub(super) fn plan_open_binding(
    projection: &Projection,
    (work_session_id, binding_id, reference): (WorkSessionId, BindingId, &BindingRef),
    now: u64,
) -> Result<Vec<(EventKind, EventPayload)>, Error> {
    let session = projection
        .work_session(work_session_id)
        .ok_or_else(|| not_found(ObjectKind::WorkSession, work_session_id.to_hex()))?;
    if session.state != WorkSessionState::Active {
        return Err(Error::Conflict {
            object: "work session",
            reason: "has ended".to_owned(),
        });
    }
    if session.active_binding.is_some() {
        return Err(Error::Conflict {
            object: "work session",
            reason: "already has an active binding".to_owned(),
        });
    }
    ensure_absent(
        "binding",
        projection.binding(binding_id).is_some(),
        binding_id.to_hex(),
    )?;
    let binding = BindingRecord {
        id: binding_id,
        revision: ObjectRevision::ONE,
        work_session_id,
        reference: reference.clone(),
        state: BindingState::Active,
        end_reason: None,
        opened_at: now,
        ended_at: None,
    };
    let mut updated = session.clone();
    updated.active_binding = Some(binding_id);
    updated.revision = session.revision.next()?;
    updated.updated_at = now;
    Ok(vec![
        (EventKind::BindingOpened, EventPayload::Binding(binding)),
        (
            EventKind::WorkSessionChanged,
            EventPayload::WorkSession(updated),
        ),
    ])
}

pub(super) fn plan_end_binding(
    projection: &Projection,
    (binding_id, reason): (BindingId, BindingEndReason),
    now: u64,
) -> Result<Vec<(EventKind, EventPayload)>, Error> {
    let binding = projection
        .binding(binding_id)
        .ok_or_else(|| not_found(ObjectKind::Binding, binding_id.to_hex()))?;
    if binding.state != BindingState::Active {
        return Err(Error::Conflict {
            object: "binding",
            reason: "has already ended".to_owned(),
        });
    }
    let mut ended = binding.clone();
    ended.state = BindingState::Ended;
    ended.end_reason = Some(reason);
    ended.ended_at = Some(now);
    ended.revision = binding.revision.next()?;
    let mut events = vec![(EventKind::BindingEnded, EventPayload::Binding(ended))];
    if let Some(session) = projection.work_session(binding.work_session_id)
        && session.active_binding == Some(binding_id)
    {
        let mut updated = session.clone();
        updated.active_binding = None;
        updated.revision = session.revision.next()?;
        updated.updated_at = now;
        events.push((
            EventKind::WorkSessionChanged,
            EventPayload::WorkSession(updated),
        ));
    }
    Ok(events)
}

pub(super) fn ensure_absent(object: &'static str, exists: bool, id: String) -> Result<(), Error> {
    if exists {
        Err(Error::ObjectExists { object, id })
    } else {
        Ok(())
    }
}

pub(super) const fn not_found(kind: ObjectKind, id: String) -> Error {
    Error::NotFound {
        object: kind.as_str(),
        id,
    }
}

pub(super) fn fixed_32(bytes: &[u8], field: &'static str) -> Result<[u8; 32], Error> {
    <[u8; 32]>::try_from(bytes).map_err(|_| Error::Corrupt(format!("{field} is not 32 bytes")))
}

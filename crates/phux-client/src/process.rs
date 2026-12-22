//! Durable process creation, reconciliation and exact execution stop.
use crate::{attach::connection::Connection, org};
use phux_protocol::{
    api::ExecutionRef,
    caps::{ServerFeatureExt, ServerFeatureExt2},
    ids::{
        ActivationId, AuthorityId, OperationId, ResourceKey, ResourceKind, ServerInstance,
        SessionKey, hex16, parse_hex16,
    },
    wire::frame::{
        Command, Committed, ExitPolicy, LaunchMode, LaunchSpec, OrgFilter, ResourceRecord,
    },
};

/// A verified creation receipt. Commitment alone does not imply successful execution.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ProcessCreated {
    /// Durable owning authority.
    pub authority: String,
    /// Original destination session.
    pub session: String,
    /// Durable process resource key.
    pub resource: String,
    /// Canonical operation identity for reconciliation.
    pub idempotency_key: String,
    /// Original activation, when still available.
    pub execution_ref: Option<ExecutionRef>,
    /// Whether this receipt was returned without repeating the effect.
    pub replayed: bool,
}

fn identities(session: &str, operation: &str) -> Result<(SessionKey, OperationId), String> {
    let session = SessionKey::parse(session).ok_or("invalid session key")?;
    let operation = parse_hex16(operation)
        .and_then(OperationId::new)
        .ok_or("invalid idempotency_key")?;
    Ok((session, operation))
}

/// Start an explicit argv in an absolute working directory and retain the process on exit.
///
/// # Errors
/// Invalid input, refusal, uncertain outcome or unverifiable receipt. Reconcile
/// an uncertain outcome with [`operation`] using the original key.
pub async fn create(
    conn: &mut Connection,
    session: &str,
    operation: &str,
    argv: &[String],
    cwd: &str,
) -> Result<ProcessCreated, String> {
    let (session, operation) = identities(session, operation)?;
    let launch = LaunchSpec::new(argv.to_vec()).with_cwd(Some(cwd.to_owned()));
    launch.validate_process()?;
    let command = Command::ResourceCreate {
        session,
        operation,
        kind: ResourceKind::Process,
        launch: Some(Box::new(launch)),
        name: None,
        on_exit: ExitPolicy::Retain,
        launch_mode: LaunchMode::Immediate,
        placement: None,
        retain_secs: None,
    };
    verify(conn, session, operation, command).await
}

/// Look up a retained creation without resubmitting the launch.
///
/// # Errors
/// Invalid identities, unsupported peer, request failure or missing/unverifiable
/// receipt. Lookup failure leaves the original outcome unknown.
pub async fn operation(
    conn: &mut Connection,
    session: &str,
    operation: &str,
) -> Result<ProcessCreated, String> {
    let (session, operation) = identities(session, operation)?;
    if !conn
        .server_features_ext()
        .contains(ServerFeatureExt::ApiDescription)
    {
        return Err(org::OrgError::Unsupported.to_string());
    }
    verify(
        conn,
        session,
        operation,
        Command::GetCreation { session, operation },
    )
    .await
}

fn require_process(conn: &Connection) -> Result<(), String> {
    if !conn
        .server_features_ext2()
        .contains(ServerFeatureExt2::Process)
    {
        return Err("server does not support headless process resources".into());
    }
    Ok(())
}

/// Request a stop for one execution. Acceptance does not confirm exit.
///
/// # Errors
/// Invalid identities, wrong authority, unsupported server, refusal or uncertain outcome.
pub async fn stop(
    conn: &mut Connection,
    operation: &str,
    execution: &ExecutionRef,
) -> Result<OperationId, String> {
    let operation = parse_hex16(operation)
        .and_then(OperationId::new)
        .ok_or("invalid stop operation ID")?;
    let (authority, resource, instance) = execution.validated()?;
    require_process(conn)?;
    // Check ownership on this connection even for retries. Leave activation
    // matching to the server so a replay never depends on the latest state.
    let inventory = org::fetch(conn, OrgFilter::Resource(resource), 1)
        .await
        .map_err(|e| e.to_string())?;
    if inventory.authority != authority {
        return Err(format!(
            "expected authority {authority}, connected to {}",
            inventory.authority
        ));
    }
    let command = Command::ProcessStop {
        operation,
        resource,
        activation: ActivationId::new(execution.activation),
        instance: ServerInstance::new(instance),
    };
    org::accept(conn, 2, command)
        .await
        .map(|()| operation)
        .map_err(|e| e.to_string())
}

async fn verify(
    conn: &mut Connection,
    session: SessionKey,
    operation: OperationId,
    command: Command,
) -> Result<ProcessCreated, String> {
    // Both commands return Committed. GetCreation has no mutation idempotency
    // check in org::commit, so bind the reply explicitly before following its key.
    require_process(conn)?;
    let receipt = org::commit(conn, 1, command)
        .await
        .map_err(|e| e.to_string())?;
    let key = process_key(session, operation, &receipt)?;
    let inventory = org::fetch(conn, OrgFilter::Resource(key), 2)
        .await
        .map_err(|e| format!("could not verify committed process: {e}"))?;
    let record = inventory
        .resource(&key)
        .ok_or("committed process is no longer visible")?;
    project(session, &receipt, inventory.authority, record)
}

fn process_key(
    session: SessionKey,
    operation: OperationId,
    receipt: &Committed,
) -> Result<ResourceKey, String> {
    if receipt.operation != operation || receipt.session != Some(session) {
        return Err("process receipt does not match the requested operation and session".into());
    }
    if receipt.entry.is_some() || receipt.arrangement.is_some() || receipt.target.is_some() {
        return Err("unexpected terminal placement or live target in process receipt".into());
    }
    receipt
        .resource
        .ok_or_else(|| "process receipt missing resource".into())
}

fn project(
    session: SessionKey,
    receipt: &Committed,
    authority: AuthorityId,
    record: &ResourceRecord,
) -> Result<ProcessCreated, String> {
    if receipt.authority != Some(authority) {
        return Err("process receipt missing or mismatched authority".into());
    }
    if record.kind != ResourceKind::Process || record.session != session {
        return Err("creation does not identify a process in the requested session".into());
    }
    let authority = authority.to_string();
    let resource = record.key.to_string();
    // Never substitute the record's latest activation on replay.
    let execution_ref = receipt.activation.map(|activation| ExecutionRef {
        authority: authority.clone(),
        resource: resource.clone(),
        activation: activation.id.get(),
        instance: hex16(activation.instance.as_bytes()),
    });
    Ok(ProcessCreated {
        authority,
        session: session.to_string(),
        resource,
        idempotency_key: receipt.operation.to_hex(),
        execution_ref,
        replayed: receipt.replayed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_protocol::{
        ids::Revision,
        wire::frame::{ActivationInfo, ExecState},
    };

    #[test]
    fn lookup_requires_the_original_unplaced_creation() -> Result<(), String> {
        let session = SessionKey::new([1; 16]).ok_or("invalid session key")?;
        let operation = OperationId::new([2; 16]).ok_or("invalid operation")?;
        let key = ResourceKey::new([3; 16]).ok_or("invalid resource key")?;
        let mut receipt = Committed::new(operation, Revision::new(1)).with_session(Some(session));
        assert!(process_key(session, operation, &receipt).is_err());
        receipt.resource = Some(key);
        assert_eq!(process_key(session, operation, &receipt)?, key);
        let other = OperationId::new([4; 16]).ok_or("invalid operation")?;
        assert!(process_key(session, other, &receipt).is_err());
        receipt.entry = Some([5; 16]);
        assert!(process_key(session, operation, &receipt).is_err());
        receipt.entry = None;
        receipt.session = None;
        assert!(process_key(session, operation, &receipt).is_err());
        Ok(())
    }

    #[test]
    fn replay_checks_membership_and_keeps_the_original_activation() -> Result<(), String> {
        let authority = AuthorityId::new([1; 16]).ok_or("invalid authority")?;
        let session = SessionKey::new([2; 16]).ok_or("invalid session key")?;
        let key = ResourceKey::new([3; 16]).ok_or("invalid resource key")?;
        let operation = OperationId::new([4; 16]).ok_or("invalid operation")?;
        let activation = |id| {
            ActivationInfo::new(
                ActivationId::new(id),
                ServerInstance::new([5; 16]),
                ExecState::Completed,
            )
        };
        let receipt = Committed::new(operation, Revision::new(1))
            .with_session(Some(session))
            .with_resource(Some(key))
            .with_replayed(true)
            .with_creation(Some(authority), None, None, Some(activation(1)));
        let mut record = ResourceRecord::new(key, session, Revision::new(2))
            .with_activation(Some(activation(2)));
        assert!(project(session, &receipt, authority, &record).is_err());
        record.kind = ResourceKind::Process;
        let replay = project(session, &receipt, authority, &record)?;
        assert!(replay.replayed);
        assert_eq!(replay.execution_ref.map(|pin| pin.activation), Some(1));
        let other = AuthorityId::new([6; 16]).ok_or("invalid authority")?;
        assert!(project(session, &receipt, other, &record).is_err());
        record.session = SessionKey::new([7; 16]).ok_or("invalid session key")?;
        assert!(project(session, &receipt, authority, &record).is_err());
        Ok(())
    }
}

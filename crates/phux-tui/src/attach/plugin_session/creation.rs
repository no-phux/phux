//! One non-replayed native create, retained through cancellation and late reply.
use super::{Connection, OwnedPane, courier::Courier};
use phux_protocol::ids::{OperationId, SessionKey};
use phux_protocol::wire::frame::{Command, Committed, ExitPolicy, LaunchMode, LaunchSpec};

pub(in crate::attach) struct Created {
    pub conn: Connection,
    pub result: Result<Committed, phux_client::org::OrgError>,
    pub witness_error: Option<String>,
}
pub(in crate::attach) struct PendingCreate(tokio::task::JoinHandle<Created>);
impl PendingCreate {
    pub(in crate::attach) fn start(
        mut conn: Connection,
        operation: OperationId,
        session: SessionKey,
        launch: LaunchSpec,
        courier: Courier,
    ) -> Self {
        Self(tokio::spawn(async move {
            if courier.is_retired() {
                let _ = courier.no_creation(operation).await;
                return Created {
                    conn,
                    result: Err(phux_client::org::OrgError::Unexpected(
                        "caller retired before native creation dispatch".into(),
                    )),
                    witness_error: None,
                };
            }
            let result = phux_client::org::commit(
                &mut conn,
                1,
                Command::ResourceCreate {
                    placement: None,
                    operation,
                    session,
                    kind: phux_protocol::ResourceKind::Terminal,
                    launch: Some(Box::new(launch)),
                    name: None,
                    on_exit: ExitPolicy::Remove,
                    launch_mode: LaunchMode::Immediate,
                    retain_secs: None,
                },
            )
            .await;
            let witness_error = record_result(&courier, operation, &result).await.err();
            if let Ok(receipt) = &result {
                retire_late(&courier, &mut conn, receipt).await;
            }
            Created {
                conn,
                result,
                witness_error,
            }
        }))
    }
    pub(in crate::attach) fn ready(&self) -> bool {
        self.0.is_finished()
    }
    /// Borrow the task: cancelling an await must NOT drop its retained owner.
    pub(in crate::attach) async fn wait(&mut self) -> Result<Created, String> {
        (&mut self.0).await.map_err(|error| error.to_string())
    }
}
async fn record_result(
    courier: &Courier,
    operation: OperationId,
    result: &Result<Committed, phux_client::org::OrgError>,
) -> Result<(), String> {
    match result {
        Ok(receipt) => courier.created(operation, receipt).await,
        Err(phux_client::org::OrgError::Refused(_) | phux_client::org::OrgError::Unsupported) => {
            courier.no_creation(operation).await
        }
        Err(_) => Ok(()), // Original operation remains durably uncertain; never retry Open.
    }
}
async fn retire_late(courier: &Courier, conn: &mut Connection, receipt: &Committed) {
    if !courier.is_retired() {
        return;
    }
    let Some(target) = receipt.target.as_ref() else {
        return;
    };
    let pane = OwnedPane {
        target: target.clone(),
        resource: receipt.resource,
        group: None,
    };
    if courier.verify(conn).await.is_ok() && super::retirement::close(conn, &pane).await.is_ok() {
        let _ = courier.confirmed(&[pane]).await;
    }
}

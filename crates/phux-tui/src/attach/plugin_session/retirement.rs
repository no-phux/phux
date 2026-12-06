//! Exact-activation cleanup, with observation before releasing the courier.
use super::{Connection, OwnedPane};
use phux_plugin::wire::EffectResult;
use phux_protocol::wire::frame::{Command, FrameKind, OrgFilter, TerminateMode};

fn terminate(pane: &OwnedPane) -> Command {
    Command::ResourceTerminate {
        operation: phux_client::org::mint_operation(),
        target: pane.target.clone(),
        mode: TerminateMode::Force,
    }
}

pub(in crate::attach) async fn close(
    conn: &mut Connection,
    pane: &OwnedPane,
) -> Result<(), EffectResult> {
    let result = phux_client::org::request(conn, 1, terminate(pane))
        .await
        .map_err(|error| classify(&error))?;
    match result.0 {
        phux_client::org::OrgOutcome::Accepted => {}
        phux_client::org::OrgOutcome::Refused(reason) => {
            return Err(classify(&phux_client::org::OrgError::Refused(reason)));
        }
        _ => return Err(unknown("owned execution cleanup was not acknowledged")),
    }
    tokio::time::timeout(std::time::Duration::from_secs(3), wait(conn, &[pane]))
        .await
        .map_err(|_| unknown("owned execution retirement not observed before deadline"))?
}

pub(super) async fn retire_all(
    mut conn: Connection,
    server: Vec<u8>,
    owned: std::collections::BTreeMap<String, OwnedPane>,
) -> bool {
    if conn.server_id() != Some(server.as_slice()) {
        return false;
    }
    let retired = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        // Send every owned exact cleanup once before observing any slow exit, so
        // one slow execution cannot prevent retirement of its owned siblings.
        for (index, pane) in owned.values().enumerate() {
            let frame = FrameKind::Command {
                request_id: u32::try_from(index).unwrap_or(0) + 1,
                command: terminate(pane),
            };
            conn.send(&frame)
                .await
                .map_err(|error| unknown(&error.to_string()))?;
        }
        let panes: Vec<_> = owned.values().collect();
        wait(&mut conn, &panes).await
    })
    .await;
    match retired {
        Ok(Ok(())) => true,
        outcome => {
            let targets: Vec<_> = owned
                .values()
                .map(|pane| (&pane.target, pane.resource))
                .collect();
            tracing::warn!(?outcome, ?targets, incarnation = ?server, "owned plugin execution retirement unconfirmed; retained exact courier handoff");
            false
        }
    }
}

async fn wait(conn: &mut Connection, panes: &[&OwnedPane]) -> Result<(), EffectResult> {
    let mut pending: Vec<_> = panes.to_vec();
    while !pending.is_empty() {
        let mut remaining = Vec::new();
        for pane in pending {
            if !observed_retired(conn, pane).await? {
                remaining.push(pane);
            }
        }
        pending = remaining;
        if !pending.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }
    Ok(())
}
pub(super) async fn observed_retired(
    conn: &mut Connection,
    pane: &OwnedPane,
) -> Result<bool, EffectResult> {
    let key = pane
        .resource
        .ok_or_else(|| unknown("created execution receipt lacks a durable resource identity"))?;
    let inventory = phux_client::org::fetch(conn, OrgFilter::Resource(key), 4096)
        .await
        .map_err(|error| unknown(&format!("retirement observation failed: {error}")))?;
    let Some(record) = inventory.resource(&key) else {
        return Ok(true);
    };
    let Some(activation) = record.activation else {
        return Ok(true);
    };
    if activation.id != pane.target.activation || activation.instance != pane.target.instance {
        return Ok(true);
    }
    if phux_client::org::is_inactive(Some(activation.state)) {
        return Ok(true);
    }
    if record.live.as_ref() != Some(&pane.target.resource) {
        return Err(unknown(
            "durable resource no longer attests the captured live handle",
        ));
    }
    Ok(false)
}
fn classify(error: &phux_client::org::OrgError) -> EffectResult {
    match error {
        phux_client::org::OrgError::OutcomeUnknown { .. } => unknown(&error.to_string()),
        _ => super::refused(error.to_string()),
    }
}
/// The existing invocation's exact owners moved together out of UI/Drop.
pub(super) struct Retirement {
    session: Option<phux_plugin::ActionSession>,
    completion_seen: bool,
    conn: Option<Connection>,
    server: Vec<u8>,
    owned: std::collections::BTreeMap<String, OwnedPane>,
    courier: Option<super::courier::Courier>,
    pending: Option<super::creation::PendingCreate>,
}
impl Retirement {
    pub(super) fn take(invocation: &mut super::Invocation) -> Self {
        invocation.session.cancel();
        invocation.retire_dialog();
        if let Some(courier) = &invocation.courier {
            courier.revoke();
        }
        Self {
            session: invocation.session.take(),
            completion_seen: invocation.completion_seen,
            conn: invocation.control.take(),
            server: invocation.server.clone(),
            owned: std::mem::take(&mut invocation.owned),
            courier: invocation.courier.take(),
            pending: invocation.pending_create.take(),
        }
    }
    async fn finish_pending(&mut self) {
        let Some(mut pending) = self.pending.take() else {
            return;
        };
        if let Ok(Ok(created)) =
            tokio::time::timeout(std::time::Duration::from_secs(4), pending.wait()).await
        {
            self.conn = Some(created.conn);
            if let Ok(receipt) = created.result
                && let Some(target) = receipt.target
            {
                self.owned.insert(
                    "retiring-pending".into(),
                    OwnedPane {
                        target,
                        resource: receipt.resource,
                        group: None,
                    },
                );
            }
        }
        // Timeout does not cancel/replay the owned native task; its lease and
        // pre-dispatch receipt survive, and its late success retires exactly.
    }
    async fn retire_owned(&mut self) {
        let Some(conn) = self.conn.take() else {
            return;
        };
        let mut conn = conn;
        if let Some(courier) = &self.courier
            && courier.verify(&mut conn).await.is_err()
        {
            return;
        }
        let panes: Vec<_> = self.owned.values().cloned().collect();
        if retire_all(conn, self.server.clone(), std::mem::take(&mut self.owned)).await
            && let Some(courier) = &self.courier
            && let Err(error) = courier.confirmed(&panes).await
        {
            tracing::warn!(%error, "confirmed retirement evidence retained for inspection");
        }
    }
    pub(super) async fn finish(mut self) {
        if let Some(courier) = &self.courier {
            courier.mark_retired().await;
        }
        self.finish_pending().await;
        self.retire_owned().await;
        if !self.completion_seen
            && let Some(session) = self.session.as_mut()
        {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), session.finish()).await;
        }
        self.session.take(); // Drop endpoint before attempting exclusive courier cleanup.
        if let Some(courier) = self.courier.take() {
            courier.finish().await;
        }
    }
}

fn unknown(reason: &str) -> EffectResult {
    EffectResult::UnknownDelivery {
        reason: reason.to_owned(),
    }
}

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
) {
    if conn.server_id() != Some(server.as_slice()) {
        return;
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
        Ok(Ok(())) => {}
        outcome => {
            let targets: Vec<_> = owned
                .values()
                .map(|pane| (&pane.target, pane.resource))
                .collect();
            tracing::warn!(?outcome, ?targets, incarnation = ?server, "owned plugin execution retirement unconfirmed; reconcile exact executions without retrying by handle");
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
async fn observed_retired(conn: &mut Connection, pane: &OwnedPane) -> Result<bool, EffectResult> {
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
    Ok(phux_client::org::is_inactive(Some(activation.state)))
}
fn classify(error: &phux_client::org::OrgError) -> EffectResult {
    match error {
        phux_client::org::OrgError::OutcomeUnknown { .. } => unknown(&error.to_string()),
        _ => super::refused(error.to_string()),
    }
}
fn unknown(reason: &str) -> EffectResult {
    EffectResult::UnknownDelivery {
        reason: reason.to_owned(),
    }
}

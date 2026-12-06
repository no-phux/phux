//! One bounded native retirement pass over the shared store, never creation replay.
use super::*;
use crate::attach::connection::Connection;
use phux_client::org::OrgOutcome;
use phux_plugin::InvocationEntry;
use phux_protocol::wire::frame::Command;
use std::path::Path;

type Entries = (InvocationStore, Vec<InvocationEntry>);

pub(in crate::attach) async fn run(socket: PathBuf, server: Vec<u8>) {
    let found = match read_store().await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, "native courier store remains unresolved");
            return;
        }
    };
    let Some((store, entries)) = found else {
        return;
    };
    for entry in entries {
        let resolved = entry.resolved;
        let Some((receipt, data)) = native_entry(entry, &socket, &server) else {
            continue;
        };
        let id = receipt.id().to_owned();
        if let Err(error) = recover(&store, receipt, data, resolved).await {
            tracing::warn!(%error, %id, "exact native courier handoff remains inspectable");
        }
    }
}
fn native_entry(
    entry: InvocationEntry,
    socket: &Path,
    server: &[u8],
) -> Option<(InvocationReceipt, Evidence)> {
    if entry.diagnostic.is_some() {
        return None;
    }
    let receipt = entry.receipt?;
    let data: Evidence = serde_json::from_str(receipt.evidence()?).ok()?;
    if !same_retired_owner(&data, socket, server) {
        return None;
    }
    Some((receipt, data))
}
fn same_retired_owner(data: &Evidence, socket: &Path, server: &[u8]) -> bool {
    data.host == "phux-tui-v1" && data.retired && data.server == server && data.socket == socket
}
async fn read_store() -> Result<Option<Entries>, String> {
    tokio::task::spawn_blocking(|| -> io::Result<Option<Entries>> {
        let path = InvocationStore::default_path();
        if !path.try_exists()? {
            return Ok(None);
        }
        let store = InvocationStore::open(&path)?;
        Ok(Some((store.clone(), store.entries()?)))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}
async fn reopen(
    store: &InvocationStore,
    receipt: &InvocationReceipt,
) -> Result<InvocationLease, String> {
    let store = store.clone();
    let receipt = receipt.clone();
    tokio::task::spawn_blocking(move || store.reopen(&receipt))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}
async fn connect(data: &Evidence) -> Result<Connection, String> {
    let mut conn = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        Connection::connect(&data.socket),
    )
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    conn.set_reply_deadline(Some(std::time::Duration::from_secs(3)));
    verify(&mut conn, data).await?;
    Ok(conn)
}
async fn recover(
    store: &InvocationStore,
    receipt: InvocationReceipt,
    mut data: Evidence,
    resolved: bool,
) -> Result<(), String> {
    if resolved {
        return release(store, receipt, true).await;
    }
    let lease = reopen(store, &receipt).await?;
    let conn = connect(&data).await?;
    let receipt = retire_record(conn, store, receipt, &mut data).await?;
    drop(lease);
    if data.creations.is_empty() {
        release(store, receipt, false).await?;
    }
    Ok(())
}
async fn retire_record(
    mut conn: Connection,
    store: &InvocationStore,
    mut receipt: InvocationReceipt,
    data: &mut Evidence,
) -> Result<InvocationReceipt, String> {
    recover_unknown(&mut conn, data).await?;
    let panes = reconcile_known(&mut conn, data).await?;
    receipt = update(store, receipt, data).await?;
    if super::super::retirement::retire_all(conn, data.server.clone(), panes).await {
        data.creations
            .retain(|creation| creation.execution.is_none());
        receipt = update(store, receipt, data).await?;
    }
    Ok(receipt)
}
async fn recover_unknown(conn: &mut Connection, data: &mut Evidence) -> Result<(), String> {
    let session = SessionKey::new(data.session).ok_or("invalid captured destination")?;
    for creation in &mut data.creations {
        if creation.execution.is_some() {
            continue;
        }
        let operation =
            OperationId::new(creation.operation).ok_or("invalid captured creation operation")?;
        let result =
            phux_client::org::request(conn, 5000, Command::GetCreation { operation, session })
                .await;
        if let Ok((OrgOutcome::Committed(receipt), _)) = result {
            if receipt.operation != operation || receipt.session != Some(session) {
                return Err("foreign creation receipt".into());
            }
            creation
                .committed_frame
                .get_or_insert_with(|| super::committed_frame(&receipt));
            if let Some(target) = receipt.target {
                creation.execution = Some(
                    Execution::capture(&OwnedPane {
                        target,
                        resource: receipt.resource,
                        group: None,
                    })
                    .map_err(|e| e.to_string())?,
                );
            }
        }
        // NotFound/unsupported/unknown does NOT prove an unplaced create never
        // happened. Preserve the original operation; never resubmit Open.
    }
    Ok(())
}
async fn reconcile_known(
    conn: &mut Connection,
    data: &mut Evidence,
) -> Result<std::collections::BTreeMap<String, OwnedPane>, String> {
    let mut panes = std::collections::BTreeMap::new();
    let mut retired = Vec::new();
    for creation in &data.creations {
        let Some(execution) = &creation.execution else {
            continue;
        };
        let pane = execution
            .pane()
            .ok_or("invalid captured execution witness")?;
        if super::super::retirement::observed_retired(conn, &pane)
            .await
            .map_err(|error| format!("{error:?}"))?
        {
            retired.push(creation.operation);
        } else {
            panes.insert(panes.len().to_string(), pane);
        }
    }
    data.creations
        .retain(|creation| !retired.contains(&creation.operation));
    Ok(panes)
}
async fn update(
    store: &InvocationStore,
    receipt: InvocationReceipt,
    data: &Evidence,
) -> Result<InvocationReceipt, String> {
    let evidence = serde_json::to_string(data).map_err(|e| e.to_string())?;
    let store = store.clone();
    tokio::task::spawn_blocking(move || update_witness(&store, &receipt, &evidence))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}
async fn release(
    store: &InvocationStore,
    receipt: InvocationReceipt,
    resolved: bool,
) -> Result<(), String> {
    let store = store.clone();
    tokio::task::spawn_blocking(move || {
        if resolved {
            store.finish_resolved(receipt.id())
        } else {
            store.resolve(&receipt)
        }
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

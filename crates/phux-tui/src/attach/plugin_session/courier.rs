//! Host-owned evidence in the shared same-path invocation store (no second journal).
use super::OwnedPane;
use phux_plugin::{InvocationLease, InvocationReceipt, InvocationStore};
use phux_protocol::ids::{
    ActivationId, AuthorityId, OperationId, ResourceKey, ServerInstance, SessionKey,
};
use phux_protocol::wire::frame::{Committed, LiveTarget};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone)]
pub(in crate::attach) struct Courier {
    state: Arc<Mutex<State>>,
    retired: Arc<AtomicBool>,
    // Every cloned native/FS worker has an independent pin. Finishing the UI
    // owner cannot release a still-running worker's same-path lease.
    pin: Option<InvocationLease>,
}
struct State {
    lease: Option<InvocationLease>,
    store: InvocationStore,
    receipt: Option<InvocationReceipt>,
    evidence: Evidence,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Evidence {
    pub host: String,
    pub socket: PathBuf,
    pub server: Vec<u8>,
    pub authority: [u8; 16],
    pub session: [u8; 16],
    pub retired: bool,
    pub client: Option<u32>,
    pub presentation: phux_plugin::ActionTarget,
    pub creations: Vec<Creation>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Creation {
    pub operation: [u8; 16],
    /// Original immutable wire receipt, retained even without a live projection.
    /// Diagnostic data only: never send this frame or infer cleanup authority from it.
    #[serde(default)]
    pub committed_frame: Option<Vec<u8>>,
    pub execution: Option<Execution>,
}

impl Creation {
    pub(super) fn retain_committed(&mut self, receipt: &Committed) {
        if self.committed_frame.is_some() {
            return;
        }
        self.committed_frame = Some(committed_frame(receipt));
    }
}

fn committed_frame(receipt: &Committed) -> Vec<u8> {
    use phux_protocol::wire::frame::{CommandResult, CommandValue, FrameKind};
    let mut encoded = bytes::BytesMut::new();
    FrameKind::CommandResult {
        request_id: 1,
        result: CommandResult::OkWith(CommandValue::Committed(Box::new(receipt.clone()))),
    }
    .encode(&mut encoded);
    encoded.to_vec()
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Execution {
    resource: Option<[u8; 16]>,
    handle: u32,
    activation: u64,
    instance: [u8; 16],
}
impl Execution {
    pub(super) fn capture(pane: &OwnedPane) -> io::Result<Self> {
        let phux_protocol::ResourceId::Local { id } = pane.target.resource else {
            return Err(io::Error::other(
                "local courier received a foreign execution",
            ));
        };
        Ok(Self {
            resource: pane.resource.map(|key| *key.as_bytes()),
            handle: id,
            activation: pane.target.activation.get(),
            instance: *pane.target.instance.as_bytes(),
        })
    }
    pub(super) fn pane(&self) -> Option<OwnedPane> {
        if self.activation == 0 || self.handle == 0 {
            return None;
        }
        Some(OwnedPane {
            target: LiveTarget {
                resource: phux_protocol::ResourceId::local(self.handle),
                activation: ActivationId::new(self.activation),
                instance: ServerInstance::new(self.instance),
            },
            resource: self.resource.and_then(ResourceKey::new),
            group: None,
        })
    }
}
impl State {
    fn publish(&mut self) -> io::Result<()> {
        let data = serde_json::to_string(&self.evidence).map_err(io::Error::other)?;
        let receipt = match &self.receipt {
            Some(receipt) => update_witness(&self.store, receipt, &data)?,
            None => self.store.preserve(
                self.lease
                    .as_ref()
                    .ok_or_else(|| io::Error::other("courier pin retired"))?,
                &data,
            )?,
        };
        self.receipt = Some(receipt);
        Ok(())
    }
}
/// Retry only compare-current host metadata under transient store contention.
/// This never preserves an initial admission, submits an Open, or retries RPC.
fn update_witness(
    store: &InvocationStore,
    receipt: &InvocationReceipt,
    data: &str,
) -> io::Result<InvocationReceipt> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        match store.update(receipt, data) {
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

impl Courier {
    pub(in crate::attach) fn new(
        lease: InvocationLease,
        socket: PathBuf,
        server: Vec<u8>,
        authority: AuthorityId,
        session: SessionKey,
        client: Option<u32>,
        presentation: phux_plugin::ActionTarget,
    ) -> Self {
        let store = lease.store();
        Self {
            pin: Some(lease.clone()),
            state: Arc::new(Mutex::new(State {
                lease: Some(lease),
                store,
                receipt: None,
                evidence: Evidence {
                    host: "phux-tui-v1".into(),
                    socket,
                    server,
                    authority: *authority.as_bytes(),
                    session: *session.as_bytes(),
                    retired: false,
                    client,
                    presentation,
                    creations: Vec::new(),
                },
            })),
            retired: Arc::new(AtomicBool::new(false)),
        }
    }
    pub(in crate::attach) fn revoke(&self) {
        self.retired.store(true, Ordering::Release);
    }
    pub(in crate::attach) fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire)
    }

    async fn change(
        &self,
        action: impl FnOnce(&mut State) -> io::Result<()> + Send + 'static,
    ) -> Result<(), String> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut state = this
                .state
                .lock()
                .map_err(|_| io::Error::other("courier evidence lock poisoned"))?;
            action(&mut state)
        })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
    }
    pub(super) async fn evidence(&self) -> Result<Evidence, String> {
        let state = self.state.clone();
        tokio::task::spawn_blocking(move || {
            state
                .lock()
                .map(|state| state.evidence.clone())
                .map_err(|_| "courier evidence lock poisoned".to_owned())
        })
        .await
        .map_err(|error| error.to_string())?
    }
    pub(in crate::attach) async fn verify(
        &self,
        conn: &mut super::Connection,
    ) -> Result<(), String> {
        let evidence = self.evidence().await?;
        verify(conn, &evidence).await
    }

    /// Successful durable preservation is the ONLY permission to submit this operation.
    pub(in crate::attach) async fn prepare(&self, operation: OperationId) -> Result<(), String> {
        let retired = self.retired.clone();
        self.change(move |state| {
            if retired.load(Ordering::Acquire) {
                return Err(io::Error::other(
                    "caller retired before native creation preservation",
                ));
            }
            state.evidence.creations.push(Creation {
                operation: *operation.as_bytes(),
                committed_frame: None,
                execution: None,
            });
            if let Err(error) = state.publish() {
                // The caller cannot submit on Err. Do not accumulate fake
                // pending work if a child keeps asking after preservation refusal.
                state
                    .evidence
                    .creations
                    .retain(|entry| entry.operation != *operation.as_bytes());
                return Err(error);
            }
            Ok(())
        })
        .await
    }
    pub(in crate::attach) async fn created(
        &self,
        operation: OperationId,
        committed: &Committed,
    ) -> Result<(), String> {
        let original = committed.clone();
        let execution = committed
            .target
            .as_ref()
            .map(|target| {
                Execution::capture(&OwnedPane {
                    target: target.clone(),
                    resource: committed.resource,
                    group: None,
                })
            })
            .transpose()
            .map_err(|error| error.to_string())?;
        self.change(move |state| {
            let pending = state
                .evidence
                .creations
                .iter_mut()
                .find(|entry| entry.operation == *operation.as_bytes())
                .ok_or_else(|| io::Error::other("creation witness missing before receipt"))?;
            pending.retain_committed(&original);
            pending.execution = execution;
            state.publish()
        })
        .await
    }
    pub(in crate::attach) async fn no_creation(
        &self,
        operation: OperationId,
    ) -> Result<(), String> {
        self.change(move |state| {
            state
                .evidence
                .creations
                .retain(|entry| entry.operation != *operation.as_bytes());
            state.publish()
        })
        .await
    }
    pub(in crate::attach) async fn confirmed(&self, panes: &[OwnedPane]) -> Result<(), String> {
        let executions: Vec<_> = panes
            .iter()
            .map(Execution::capture)
            .collect::<io::Result<_>>()
            .map_err(|error| error.to_string())?;
        self.change(move |state| {
            state.evidence.creations.retain(|entry| {
                !entry
                    .execution
                    .as_ref()
                    .is_some_and(|execution| executions.contains(execution))
            });
            state.publish()
        })
        .await
    }
    pub(in crate::attach) async fn mark_retired(&self) {
        self.revoke();
        if let Err(error) = self
            .change(|state| {
                state.evidence.retired = true;
                state.publish()
            })
            .await
        {
            tracing::warn!(%error, "native courier retirement evidence remains inspectable");
        }
    }
    /// Never release an unresolved directory. Resolve only empty, proven evidence
    /// after endpoint/worker pins are gone; `WouldBlock` retries data cleanup only.
    pub(in crate::attach) async fn finish(mut self) {
        let state = self.state.clone();
        self.pin.take();
        let result = tokio::task::spawn_blocking(move || -> io::Result<()> {
            let (store, receipt, evidence) = {
                let mut state = state.lock().map_err(|_| io::Error::other("courier lock poisoned"))?;
                state.lease.take();
                (state.store.clone(), state.receipt.clone(), state.evidence.clone())
            };
            if !evidence.creations.is_empty() {
                tracing::warn!(id = ?receipt.as_ref().map(InvocationReceipt::id), "unresolved native execution retains the original courier and operation evidence");
            }
            let Some(receipt) = receipt.filter(|_| evidence.creations.is_empty()) else { return Ok(()); };
            for _ in 0..20 {
                match resolve_empty(&store, &receipt, &evidence) {
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(5)),
                    result => return result,
                }
            }
            Err(io::Error::new(io::ErrorKind::WouldBlock, "courier still pinned; retained for exact recovery"))
        }).await;
        if !matches!(result, Ok(Ok(()))) {
            tracing::warn!(?result, "native courier cleanup retained in shared store");
        }
    }
}

impl Evidence {
    fn same_owner(&self, other: &Self) -> bool {
        self.host == other.host
            && self.socket == other.socket
            && self.server == other.server
            && self.authority == other.authority
            && self.session == other.session
            && self.client == other.client
            && self.presentation == other.presentation
    }
}
fn resolve_empty(
    store: &InvocationStore,
    captured: &InvocationReceipt,
    expected: &Evidence,
) -> io::Result<()> {
    let Some(entry) = store
        .entries()?
        .into_iter()
        .find(|entry| entry.id == captured.id())
    else {
        return Ok(());
    };
    if let Some(diagnostic) = entry.diagnostic {
        return Err(io::Error::other(diagnostic));
    }
    let receipt = entry
        .receipt
        .ok_or_else(|| io::Error::other("courier receipt unavailable"))?;
    validate_empty(&receipt, captured, expected, entry.resolved)?;
    if entry.resolved {
        return store.finish_resolved(receipt.id());
    }
    store.resolve(&receipt)
}
fn validate_empty(
    receipt: &InvocationReceipt,
    captured: &InvocationReceipt,
    expected: &Evidence,
    resolved: bool,
) -> io::Result<()> {
    let data: Evidence =
        serde_json::from_str(receipt.evidence().unwrap_or("")).map_err(io::Error::other)?;
    if !data.same_owner(expected) || receipt.invocation_path() != captured.invocation_path() {
        return Err(io::Error::other(
            "courier owner changed; no cleanup authority",
        ));
    }
    if !resolved && (!data.retired || !data.creations.is_empty()) {
        return Err(io::Error::other(
            "latest courier evidence remains unresolved",
        ));
    }
    Ok(())
}

pub(super) async fn verify(
    conn: &mut super::Connection,
    evidence: &Evidence,
) -> Result<(), String> {
    if conn.server_id() != Some(evidence.server.as_slice()) {
        return Err("courier control reached another server incarnation".into());
    }
    let session = SessionKey::new(evidence.session).ok_or("invalid captured courier session")?;
    let inventory = phux_client::org::fetch(
        conn,
        phux_protocol::wire::frame::OrgFilter::Session(session),
        6000,
    )
    .await
    .map_err(|error| error.to_string())?;
    if inventory.authority.as_bytes() != &evidence.authority {
        return Err("courier authority replaced".into());
    }
    Ok(())
}

pub(in crate::attach) mod recovery;

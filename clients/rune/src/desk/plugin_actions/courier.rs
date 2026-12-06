//! Shared same-directory lease/store bridge. Filesystem durability runs off UI;
//! native admission is revalidated only AFTER preservation succeeds.
use super::{Courier, Creation, Dialogue, Preparing, ResolveStatus, Retirement, Scope, Waiting};
use crate::desk::Desk;
use phux_client_runtime::{
    Client,
    control::{SpawnRequest, mint_operation},
};
use phux_protocol::ids::OperationId;

pub(super) enum PreparationPoll {
    Pending,
    Ready,
    Failed,
}

impl Desk {
    pub(super) fn begin_plugin_creation(
        &self,
        d: &mut Dialogue,
        client: &Client,
        launch: SpawnRequest,
    ) -> Result<Option<u32>, String> {
        let operation = mint_operation();
        if d.session.is_none() {
            return Self::queue_plugin_creation(d, client, launch, operation)
                .map(Some)
                .ok_or_else(|| "Native creation scope retired.".into());
        }
        if d.courier_start.is_some() {
            return Err("A courier admission is already pending.".into());
        }
        let lease = match &d.courier {
            Some(courier) => courier
                .lease
                .clone()
                .ok_or("Courier is resolving; no new creation admitted.")?,
            None => d
                .session
                .as_ref()
                .ok_or("Invocation retired.")?
                .invocation_lease(),
        };
        let evidence = evidence(&d.scope, &d.creations, Some(operation))?;
        let latest = d.courier.as_ref().map(|courier| courier.receipt.clone());
        let working = super::worker(self.waker.clone(), move || {
            preserve(lease, latest.as_ref(), &evidence, operation)
        })?;
        d.courier_start = Some(Preparing {
            operation,
            launch,
            working: Some(working),
        });
        Ok(None)
    }

    pub(super) fn poll_plugin_preparation(&mut self, d: &mut Dialogue) -> PreparationPoll {
        let Some(preparing) = d.courier_start.as_mut() else {
            return PreparationPoll::Ready;
        };
        let Some(result) = super::receive(&mut preparing.working) else {
            return PreparationPoll::Pending;
        };
        let Some(preparing) = d.courier_start.take() else {
            return PreparationPoll::Failed;
        };
        let courier = match result {
            Ok(courier) => courier,
            Err(reason) => return answered(self.refuse_preparation(d, &reason)),
        };
        d.courier = Some(courier);
        if !self.plugin_dialogue_current(d) || !self.prepared_placement_current(d) {
            return answered(self.refuse_preparation(d, "Original creation scope/presentation retired after preservation; no native command queued."));
        }
        let client = d.scope.owner.clone();
        let Some(request) =
            Self::queue_plugin_creation(d, &client, preparing.launch, preparing.operation)
        else {
            return answered(self.refuse_preparation(
                d,
                "Native scope retired after courier preservation; no command queued.",
            ));
        };
        answered(self.finish_prepared_handoff(d, request))
    }

    fn prepared_placement_current(&self, d: &Dialogue) -> bool {
        match d.waiting {
            Some(Waiting::PreparingOpen { .. }) => true,
            Some(Waiting::Overlay { .. }) => self.connection.popup.owned_by(d.serial),
            _ => false,
        }
    }

    fn finish_prepared_handoff(&mut self, d: &mut Dialogue, request: u32) -> bool {
        match d.waiting.take() {
            Some(Waiting::PreparingOpen {
                request: effect,
                placement,
            }) => {
                let Some(spawn) =
                    self.accept_spawn(phux_client_runtime::control::WorkflowSubmission::Queued {
                        request_id: request,
                    })
                else {
                    return false;
                };
                d.waiting = Some(Waiting::Open {
                    request: effect,
                    spawn,
                    placement,
                });
                true
            }
            Some(waiting @ Waiting::Overlay { .. }) => {
                d.waiting = Some(waiting);
                self.install_declared_popup_request(d.serial, request)
            }
            waiting => {
                d.waiting = waiting;
                false
            }
        }
    }

    fn refuse_preparation(&mut self, d: &mut Dialogue, reason: &str) -> bool {
        let request = match d.waiting.take() {
            Some(Waiting::PreparingOpen { request, .. } | Waiting::Overlay { request }) => request,
            waiting => {
                d.waiting = waiting;
                return false;
            }
        };
        if self.connection.popup.owned_by(d.serial) {
            self.close_popup(&d.scope.owner, false);
        }
        d.reply(request, super::effects::refused(reason))
    }

    pub(in crate::desk) fn plugin_popup_preparation_failed(&mut self, serial: u64, reason: &str) {
        let Some(mut d) = self.plugins.dialogue.take() else {
            return;
        };
        if d.serial != serial {
            self.plugins.dialogue = Some(d);
            return;
        }
        let keep = self.refuse_preparation(&mut d, reason);
        if keep {
            self.plugins.dialogue = Some(d);
        } else {
            self.close_plugin_presentations(&mut d);
        }
    }
}

const fn answered(keep: bool) -> PreparationPoll {
    if keep {
        PreparationPoll::Ready
    } else {
        PreparationPoll::Failed
    }
}

fn preserve(
    lease: phux_plugin::InvocationLease,
    latest: Option<&phux_plugin::InvocationReceipt>,
    evidence: &str,
    operation: OperationId,
) -> Result<Courier, String> {
    let store = lease.store();
    let receipt = latest
        .map_or_else(
            || store.preserve(&lease, evidence),
            |receipt| store.update(receipt, evidence),
        )
        .map_err(|error| format!("Courier preservation refused before native creation: {error}"))?;
    Ok(Courier {
        prepared: Some(operation),
        lease: Some(lease),
        store,
        receipt,
        resolving: None,
    })
}

pub(super) fn adopt_preparation(r: &mut Retirement) -> Option<String> {
    let result = r
        .courier_start
        .as_mut()
        .and_then(|preparing| super::receive(&mut preparing.working))?;
    r.courier_start = None;
    match result {
        Ok(courier) => {
            r.courier = Some(courier);
            None
        }
        Err(reason) => Some(reason),
    }
}

/// Called only after exact native retirement AND shared worker completion.
pub(super) fn finish(r: &mut Retirement) -> Result<bool, String> {
    if r.courier_start.is_some() {
        return Ok(false);
    }
    drop(r.session.take());
    let Some(courier) = r.courier.as_mut() else {
        return Ok(true);
    };
    if let Some(result) = super::receive(&mut courier.resolving) {
        match result? {
            ResolveStatus::Done => {
                r.courier = None;
                return Ok(true);
            }
            ResolveStatus::Busy => {}
            ResolveStatus::Unresolved(reason) => return Err(reason),
        }
    }
    if courier.resolving.is_some() {
        return Ok(false);
    }
    // Preserved containers do not auto-delete. Release all native/session pins
    // before the shared store attempts its exclusive, receipt-fenced resolve.
    drop(courier.lease.take());
    let store = courier.store.clone();
    let receipt = courier.receipt.clone();
    courier.resolving = Some(super::worker(None, move || {
        Ok(match store.resolve(&receipt) {
            Ok(()) => ResolveStatus::Done,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => ResolveStatus::Busy,
            Err(error) => ResolveStatus::Unresolved(format!(
                "Courier remains recoverable at {}: {error}",
                receipt.id()
            )),
        })
    })?);
    Ok(false)
}

/// Off-UI bounded handoff. Persistence already preceded every native dispatch;
/// a failed update leaves the previous exact operation record reachable.
pub(super) fn retain_unresolved(r: &mut Retirement) -> Result<(), String> {
    let mut payload: serde_json::Value = serde_json::from_str(&evidence(
        &r.scope,
        &r.creations,
        r.courier_start.as_ref().map(|p| p.operation),
    )?)
    .map_err(|error| error.to_string())?;
    payload["retirement"] = serde_json::json!({
        "worker_reaped": r.completed, "blocked": r.blocked,
        "cleanup_operation": r.cleanup.map(|operation| super::hex_id(operation.as_bytes())),
        "pending": pending_evidence(r.pending.as_ref()),
        "unknown_creations": r.unresolved.iter().map(|creation| serde_json::json!({"request":creation.request,"outcome":format!("{:?}",creation.outcome)})).collect::<Vec<_>>(),
    });
    let payload = bounded_evidence(&payload)?;
    preserve_unknown_worker(r, &payload)?;
    let Some(courier) = r.courier.as_mut() else {
        return Ok(());
    };
    if courier.lease.is_none() {
        return Ok(());
    } // Exact retirement already admitted resolve.
    courier.receipt = courier
        .store
        .update(&courier.receipt, &payload)
        .map_err(|error| {
            format!(
                "Unresolved courier {} retains its prior recoverable receipt: {error}",
                courier.receipt.id()
            )
        })?;
    Ok(())
}

fn preserve_unknown_worker(r: &mut Retirement, payload: &str) -> Result<(), String> {
    if r.courier.is_some() || r.courier_start.is_some() || r.completed {
        return Ok(());
    }
    let Some(session) = &r.session else {
        return Ok(());
    };
    let lease = session.invocation_lease();
    let store = lease.store();
    let receipt = store.preserve(&lease, payload).map_err(|error| {
        format!("Unknown worker courier preservation failed explicitly: {error}")
    })?;
    r.courier = Some(Courier {
        prepared: None,
        lease: Some(lease),
        store,
        receipt,
        resolving: None,
    });
    Ok(())
}

fn evidence(
    scope: &Scope,
    creations: &[Creation],
    next: Option<OperationId>,
) -> Result<String, String> {
    let created: Vec<_> = creations.iter().map(|create| serde_json::json!({
        "operation": super::hex_id(create.operation.as_bytes()), "request": create.request,
        "birth": create.birth.as_ref().map(|birth| serde_json::json!({"resource": birth.resource.to_string(), "handle": birth.target.resource.to_string(), "activation": birth.target.activation.get(), "instance": super::hex_id(birth.target.instance.as_bytes())})),
        "ownership": ownership(create.ownership), "uncertain": create.uncertain,
        "termination": create.termination.map(|(request, operation)| serde_json::json!({"request":request,"operation":super::hex_id(operation.as_bytes())})),
        "placement": create.placement,
    })).collect();
    let value = serde_json::json!({"schema_version":1,"adapter":"rune","plugin":scope.plugin,"process_observation":std::process::id(),"namespace":scope.namespace,"epoch":scope.epoch,"catalog_generation":scope.generation,"invoking_client":scope.invoking,"route":scope.route,"target":scope.target,"phase":"may_have_dispatched","pending_operation":next.map(|op|super::hex_id(op.as_bytes())),"creations":created});
    bounded_evidence(&value)
}

fn pending_evidence(pending: Option<&super::RetiredPending>) -> serde_json::Value {
    match pending {
        Some(super::RetiredPending::Spawn(request)) => {
            serde_json::json!({"kind":"creation","request":request})
        }
        Some(super::RetiredPending::Layout { operation, .. }) => {
            serde_json::json!({"kind":"arrangement","operation":super::hex_id(operation.as_bytes())})
        }
        None => serde_json::Value::Null,
    }
}

fn bounded_evidence(value: &serde_json::Value) -> Result<String, String> {
    let text = serde_json::to_string(value).map_err(|error| error.to_string())?;
    if text.len() > phux_plugin::invocation::MAX_INVOCATION_EVIDENCE_BYTES {
        return Err(
            "Native courier evidence exceeds the shared bound; no new creation admitted.".into(),
        );
    }
    Ok(text)
}

const fn ownership(ownership: super::ExecutionOwnership) -> &'static str {
    match ownership {
        super::ExecutionOwnership::Persistent => "persistent",
        super::ExecutionOwnership::Invocation => "invocation",
        super::ExecutionOwnership::Withdrawn => "withdrawn",
        super::ExecutionOwnership::Relinquished => "relinquished",
    }
}

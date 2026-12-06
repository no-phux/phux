//! Non-UI handoff of the window's existing, bounded invocation owners. Ordinary
//! durable panes are untouched. Every native dispatch already has a shared,
//! durable same-directory receipt. A finite observation window transfers any
//! uncertainty to that recoverable store, never to a TTL or leaked pointer.
use super::{RetiredPending, Retirement};
use crate::desk::Desk;
use phux_client_runtime::{Client, control::Event};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HANDOFF_WINDOW: Duration = Duration::from_secs(5);

impl Desk {
    pub(crate) fn shutdown_plugin_owners(&mut self) {
        self.retire_plugin_legacy();
        for job in &self.plugins.actions.retired {
            job.cancel();
        }
        self.retire_plugin_dialogue("Originating window closed.");
        let owners = std::mem::take(&mut self.plugins.retiring);
        if owners.is_empty() {
            return;
        }
        // Admission already caps unresolved owners at MAX_RETIREMENTS. No new
        // work/engine/catalog is constructed here, only the existing records.
        let payload = Mutex::new(Some(owners));
        let started = std::thread::Builder::new()
            .name("rune-extension-retirement".into())
            .spawn(move || {
                let owners = payload
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(mut owners) = owners
                    && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut owners))).is_err() {
                    warning("Extension shutdown owner panicked; dispatched native work already has recoverable shared courier receipts. No cleanup completion claimed.");
                }
            });
        if let Err(error) = started {
            warning(&format!(
                "Extension shutdown worker could not start: {error}. Dispatched native work already has recoverable shared courier receipts; no cleanup completion claimed."
            ));
            // Preservation preceded native dispatch. Dropping the escrow's
            // in-memory pins cannot remove a possibly live preserved courier.
        }
    }
}

fn run(owners: &mut Vec<Retirement>) {
    let deadline = Instant::now() + HANDOFF_WINDOW;
    while !owners.is_empty() && Instant::now() < deadline {
        observe(owners);
        owners.retain_mut(|r| {
            if let Some(reason) = super::courier::adopt_preparation(r) {
                warning(&reason);
            }
            finish_worker(r);
            let done = advance(r);
            if !done {
                warn_pending(r);
            }
            !done
        });
        if !owners.is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    for r in owners {
        if let Some(reason) = super::courier::adopt_preparation(r) {
            warning(&reason);
        }
        if let Err(reason) = super::courier::retain_unresolved(r) {
            warning(&reason);
        }
        warning(&format!(
            "Extension {} generation {} has unresolved original-owner retirement. Shared courier receipts remain recoverable; no native creation/termination retry or cleanup success was invented.",
            r.scope.plugin, r.scope.generation
        ));
    }
}

fn observe(owners: &mut [Retirement]) {
    for client in clients(owners) {
        let observation = client.take_activity();
        for r in owners
            .iter_mut()
            .filter(|r| Arc::ptr_eq(&r.scope.owner, &client))
        {
            if observation.events_dropped {
                r.blocked = true;
            }
            for event in &observation.events {
                apply(r, event);
            }
        }
    }
}

fn clients(owners: &[Retirement]) -> Vec<Arc<Client>> {
    let mut clients = Vec::new();
    for r in owners {
        if !clients
            .iter()
            .any(|client| Arc::ptr_eq(client, &r.scope.owner))
        {
            clients.push(r.scope.owner.clone());
        }
    }
    clients
}

fn apply(r: &mut Retirement, event: &Event) {
    match event {
        Event::CommandResult { request_id, result } => {
            if !super::execution::settle(&mut r.creations, *request_id, result) {
                super::birth::settle_retired(r, *request_id, result);
            }
        }
        Event::OrganizationOperation { operation, outcome } => {
            super::retirement::settle_layout(r, *operation, outcome);
        }
        Event::TerminalCreation {
            request_id,
            outcome,
        } if matches!(r.pending, Some(RetiredPending::Spawn(id)) if id == *request_id) => {
            r.pending = None;
            if !matches!(
                outcome,
                phux_client_runtime::control::TerminalCreationOutcome::Refused { .. }
            ) {
                r.unresolved.push(super::UnresolvedCreation {
                    request: *request_id,
                    outcome: outcome.clone(),
                });
            }
        }
        _ => {}
    }
}

fn finish_worker(r: &mut Retirement) {
    if r.completed {
        return;
    }
    let Some(session) = r.session.as_mut() else {
        r.completed = true;
        return;
    };
    match session.try_finish() {
        Ok(_) => r.completed = true,
        Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
        Err(tokio::sync::oneshot::error::TryRecvError::Closed) => r.blocked = true,
    }
}

fn advance(r: &mut Retirement) -> bool {
    if super::retirement::waiting_receipts(r) {
        return false;
    }
    if !r.panes.is_empty() {
        match super::native_cleanup::queue(r) {
            Ok(operation) => r.cleanup = operation,
            Err(error) => {
                r.blocked = true;
                warning(&error);
            }
        }
        return false;
    }
    super::execution::poll(&r.scope, &mut r.creations, &r.scope.owner, true);
    if !r.completed || !r.creations.is_empty() {
        return false;
    }
    match super::courier::finish(r) {
        Ok(done) => done,
        Err(reason) => {
            r.blocked = true;
            warning(&reason);
            false
        }
    }
}

fn warn_pending(r: &mut Retirement) {
    if r.warned.is_some() || r.started.elapsed() < Duration::from_secs(5) {
        return;
    }
    r.warned = Some(std::time::Instant::now());
    let path = r
        .session
        .as_ref()
        .map(|s| s.invocation_path().display().to_string())
        .unwrap_or_default();
    warning(&format!(
        "Closed window's extension {} generation {} still awaits exact original-owner cleanup; its private courier remains pinned at {path}. No numeric-handle kill, replay or successor-window fallback.",
        r.scope.plugin, r.scope.generation
    ));
}

#[expect(
    clippy::print_stderr,
    reason = "window is gone; report exact retained cleanup owner through the existing app stderr log"
)]
fn warning(message: &str) {
    eprintln!("{message}");
}

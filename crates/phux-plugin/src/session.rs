//! Bounded child lifecycle and channels. Clients retain all authority/admission state.
use crate::wire::{Capability, EffectReply, EffectRequest};
use crate::{PluginActionError, PluginActionRequest};
use std::path::Path;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};

mod process;

/// Hard upper bound on any dialogue, including waiting for UI and child exit.
pub const MAX_SESSION_DURATION: Duration = Duration::from_secs(120);

/// Invocation terminal outcome, distinct from individual effect replies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionOutcome {
    /// Child sent complete and exited zero.
    Completed,
    /// Owner retired the invocation or dropped its channel handle.
    Cancelled,
    /// Explicit deadline expired.
    TimedOut,
    /// Framing, ordering or process failure. See diagnostics.
    Failed,
}

/// Inspectable bounded invocation completion.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SessionOutput {
    /// Terminal outcome.
    pub outcome: SessionOutcome,
    /// Child exit code if observed.
    pub exit_code: Option<i32>,
    /// Bounded stderr and lifecycle/protocol diagnostics.
    pub diagnostics: String,
    /// Child's completion summary, if supplied.
    pub message: String,
}

/// Owned channel endpoint. Safe to poll from a synchronous UI; never borrows UI state.
/// Dropping this endpoint cancels the invocation and kills its owned process group.
#[derive(Debug)]
pub struct ActionSession {
    requests: mpsc::Receiver<EffectRequest>,
    replies: mpsc::Sender<EffectReply>,
    cancel: watch::Sender<bool>,
    completion: oneshot::Receiver<SessionOutput>,
    invocation: crate::InvocationLease,
}

impl ActionSession {
    /// Private ephemeral presentation courier, not persistent state or authority.
    /// Inject this SAME path as `PHUX_PLUGIN_INVOCATION` into only this invocation's
    /// admitted declared pane. Retain a lease until its native readers retire.
    #[must_use]
    pub fn invocation_path(&self) -> &Path {
        self.invocation.path()
    }

    /// Pin this SAME courier independently of endpoint/child completion or Drop.
    /// Preserve it before native creation can become uncertain; see `InvocationStore`.
    #[must_use]
    pub fn invocation_lease(&self) -> crate::InvocationLease {
        self.invocation.clone()
    }

    /// Await one effect. A closed stream means no more effects can arrive.
    pub async fn next_request(&mut self) -> Option<EffectRequest> {
        let mut retirement = self.cancel.subscribe();
        if self.is_retired() {
            return None;
        }
        tokio::select! {
            biased;
            _ = retirement.changed() => None,
            request = self.requests.recv() => if self.is_retired() { None } else { request },
        }
    }
    /// Check immediately before client-side admission, alongside private generation,
    /// connection epoch and captured-target checks. Retirement never grants authority.
    #[must_use]
    pub fn is_retired(&self) -> bool {
        *self.cancel.borrow() || self.requests.is_closed() || self.replies.is_closed()
    }
    /// Nonblocking bridge for synchronous adapters; poll on their own event loop.
    /// # Errors
    /// Empty means no work yet, disconnected means retired.
    pub fn try_next_request(&mut self) -> Result<EffectRequest, mpsc::error::TryRecvError> {
        if self.is_retired() {
            return Err(mpsc::error::TryRecvError::Disconnected);
        }
        let request = self.requests.try_recv()?;
        if self.is_retired() {
            return Err(mpsc::error::TryRecvError::Disconnected);
        }
        Ok(request)
    }
    /// Reply only after private captured-generation/epoch/target admission.
    /// # Errors
    /// Session retired before delivery.
    pub async fn reply(
        &self,
        reply: EffectReply,
    ) -> Result<(), mpsc::error::SendError<EffectReply>> {
        if self.is_retired() {
            return Err(mpsc::error::SendError(reply));
        }
        self.replies.send(reply).await
    }
    /// Nonblocking reply for synchronous adapters.
    /// # Errors
    /// Full or retired channel; never block the UI thread.
    pub fn try_reply(
        &self,
        reply: EffectReply,
    ) -> Result<(), mpsc::error::TrySendError<EffectReply>> {
        if self.is_retired() {
            return Err(mpsc::error::TrySendError::Closed(reply));
        }
        self.replies.try_send(reply)
    }
    /// Retire work immediately. Late replies cannot revive a session.
    pub fn cancel(&self) {
        let _ = self.cancel.send(true);
    }
    /// Wait for cleanup and completion. Call cancel first to retire outstanding UI.
    /// # Errors
    /// Worker stopped unexpectedly.
    pub async fn finish(&mut self) -> Result<SessionOutput, oneshot::error::RecvError> {
        (&mut self.completion).await
    }
    /// Nonblocking terminal result for synchronous adapters.
    /// # Errors
    /// Empty while running; closed if the worker stopped unexpectedly.
    pub fn try_finish(&mut self) -> Result<SessionOutput, oneshot::error::TryRecvError> {
        self.completion.try_recv()
    }
}

impl Drop for ActionSession {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Worker {
    requests: mpsc::Sender<EffectRequest>,
    replies: mpsc::Receiver<EffectReply>,
    cancel: watch::Receiver<bool>,
    retire: watch::Sender<bool>,
    completion: oneshot::Sender<SessionOutput>,
}

fn channels(invocation: crate::InvocationLease) -> (ActionSession, Worker) {
    let (request_tx, requests) = mpsc::channel(1);
    let (replies, reply_rx) = mpsc::channel(1);
    let (cancel, cancel_rx) = watch::channel(false);
    let (completion_tx, completion) = oneshot::channel();
    let retire = cancel.clone();
    (
        ActionSession {
            requests,
            replies,
            cancel,
            completion,
            invocation,
        },
        Worker {
            requests: request_tx,
            replies: reply_rx,
            cancel: cancel_rx,
            retire,
            completion: completion_tx,
        },
    )
}

/// Resolve once and start on the caller's Tokio runtime. Declared capabilities are
/// intersected with actual adapter support. Empty support is explicitly headless.
/// # Errors
/// Config, identity, protocol, state or context validation failed before launch.
pub fn start_action_session(
    config_path: &Path,
    request: &PluginActionRequest,
    supported: &[Capability],
) -> Result<ActionSession, PluginActionError> {
    let spec = process::SessionSpec::resolve(config_path, request, supported)?;
    start_async(spec)
}

/// Launch the exact declaration from an already captured catalog, without reloading
/// configuration. Adapters privately capture its generation and revalidate on every effect.
/// # Errors
/// Missing action, invalid protocol/context or state directory failure.
pub fn start_catalog_action_session(
    catalog: &crate::catalog::CatalogSnapshot,
    request: &PluginActionRequest,
    supported: &[Capability],
) -> Result<ActionSession, PluginActionError> {
    start_async(process::SessionSpec::from_catalog(
        catalog, request, supported,
    )?)
}

/// Exact-catalog synchronous bridge with the same owned channel endpoint.
/// # Errors
/// Resolution, state directory or runtime/thread startup failed.
pub fn start_catalog_action_session_blocking(
    catalog: &crate::catalog::CatalogSnapshot,
    request: &PluginActionRequest,
    supported: &[Capability],
) -> Result<ActionSession, PluginActionError> {
    start_blocking(process::SessionSpec::from_catalog(
        catalog, request, supported,
    )?)
}

fn start_async(spec: process::SessionSpec) -> Result<ActionSession, PluginActionError> {
    let runtime = tokio::runtime::Handle::try_current().map_err(std::io::Error::other)?;
    let (session, worker) = channels(spec.invocation());
    runtime.spawn(process::run(spec, worker));
    Ok(session)
}

/// Same channel API on a dedicated owned runtime thread, for Rune/sync embedders.
/// No live view, connection, or admission token is sent to the worker.
/// # Errors
/// Resolution or worker thread startup failed.
pub fn start_action_session_blocking(
    config_path: &Path,
    request: &PluginActionRequest,
    supported: &[Capability],
) -> Result<ActionSession, PluginActionError> {
    let spec = process::SessionSpec::resolve(config_path, request, supported)?;
    start_blocking(spec)
}

fn start_blocking(spec: process::SessionSpec) -> Result<ActionSession, PluginActionError> {
    let (session, worker) = channels(spec.invocation());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    std::thread::Builder::new()
        .name("phux-plugin-action".into())
        .spawn(move || runtime.block_on(process::run(spec, worker)))?;
    Ok(session)
}

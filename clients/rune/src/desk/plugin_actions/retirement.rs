//! Bounded retirement bookkeeping. The private courier stays pinned through
//! late spawn/layout outcomes and one exact-owned batch unmount. No blind retry.
use super::{Dialogue, OwnedPane, RetiredPending, Retirement, Scope, Waiting};
use crate::desk::{Desk, NoticeKind};
use phux_client_core::layout::{ArrangementDoc, LayoutNode};
use phux_client_core::org_ops::OrgOutcome;
use phux_client_runtime::Client;
use phux_protocol::ids::{OperationId, ResourceId};

impl Desk {
    pub(super) fn begin_plugin_retirement(&mut self, d: &mut Dialogue) {
        let popup_request = self
            .connection
            .popup
            .owned_by(d.serial)
            .then(|| self.connection.popup.pending_request())
            .flatten();
        let pending = take_pending(d, popup_request);
        if d.session.is_none() && d.owned.is_empty() && pending.is_none() && d.unresolved.is_empty()
        {
            return;
        }
        if let Some(session) = &d.session {
            session.cancel();
        }
        self.retire_dialogue_views(d);
        let panes = std::mem::take(&mut d.owned)
            .into_iter()
            .filter(|pane| !pane.overlay)
            .collect();
        let session = d.session.take();
        self.plugins.retiring.push(Retirement {
            scope: d.scope.clone(),
            completed: d.completed || session.is_none(),
            session,
            panes,
            pending,
            unresolved: std::mem::take(&mut d.unresolved),
            cleanup: None,
            blocked: false,
            requested_arrangement: false,
            warned: None,
            started: std::time::Instant::now(),
        });
    }

    fn retire_dialogue_views(&mut self, d: &Dialogue) {
        let Some(client) = d.scope.client.upgrade() else {
            return;
        };
        for pane in &d.owned {
            self.detach_plugin_pane(&d.scope, pane, &client);
        }
        if self.connection.owns_client(&client) && self.connection.popup.owned_by(d.serial) {
            self.close_popup(&client, false);
        }
    }

    pub(super) fn pump_plugin_retirements(&mut self) -> bool {
        let before = self.plugins.retiring.len();
        let mut retained = Vec::new();
        let mut changed = false;
        for mut retirement in std::mem::take(&mut self.plugins.retiring) {
            let observed = (
                retirement.completed,
                retirement.cleanup,
                retirement.panes.len(),
            );
            self.finish_retired_worker(&mut retirement);
            let done = self.advance_retirement(&mut retirement);
            changed |= observed
                != (
                    retirement.completed,
                    retirement.cleanup,
                    retirement.panes.len(),
                );
            if !done {
                retained.push(retirement);
            }
        }
        self.plugins.retiring = retained;
        changed || before != self.plugins.retiring.len()
    }

    fn finish_retired_worker(&mut self, r: &mut Retirement) {
        if r.completed {
            return;
        }
        let Some(session) = r.session.as_mut() else {
            r.completed = true;
            return;
        };
        match session.try_finish() {
            Ok(output) => {
                self.plugins.actions.note(format!(
                    "Retired {} {:?}: {} {}",
                    r.scope.plugin, output.outcome, output.message, output.diagnostics
                ));
                r.completed = true;
            }
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                self.plugins.actions.note(format!(
                    "Retired {} worker ended without a completion record.",
                    r.scope.plugin
                ));
                r.completed = true;
            }
        }
    }

    fn advance_retirement(&mut self, r: &mut Retirement) -> bool {
        if r.blocked || r.pending.is_some() || r.cleanup.is_some() || !r.unresolved.is_empty() {
            self.warn_retirement(r);
            return false;
        }
        if r.panes.is_empty() {
            return r.completed;
        }
        if !self.plugin_cleanup_current(&r.scope) {
            self.warn_retirement(r);
            return false;
        }
        match self.queue_retired_cleanup(r) {
            Ok(Some(operation)) => r.cleanup = Some(operation),
            Ok(None) => {}
            Err(why) => {
                r.blocked = true;
                self.plugins.actions.note(why);
            }
        }
        r.panes.is_empty() && r.completed && r.cleanup.is_none()
    }

    fn warn_retirement(&mut self, r: &mut Retirement) {
        if r.warned.is_none() && r.started.elapsed() >= std::time::Duration::from_secs(5) {
            r.warned = Some(std::time::Instant::now());
            self.plugins.actions.note(format!("Retired {} generation {} still awaits exact-origin cleanup evidence. Its private courier remains pinned; no handle-based retry or process termination was issued.", r.scope.plugin, r.scope.generation));
        }
    }

    fn queue_retired_cleanup(&self, r: &mut Retirement) -> Result<Option<OperationId>, String> {
        let client = r
            .scope
            .client
            .upgrade()
            .ok_or("Original cleanup client is unavailable.")?;
        let organization = client.organization();
        let Some((key, _, mut doc, _)) = organization.arrangement_document(&r.scope.session) else {
            Self::request_cleanup_arrangement(r, &client);
            return Ok(None);
        };
        if key != r.scope.arrangement {
            r.panes.clear();
            return Ok(None);
        }
        if !self.observe_cleanup_panes(r) {
            return Ok(None);
        }
        if r.panes.is_empty() {
            return Ok(None);
        }
        for pane in &r.panes {
            if pane.uncertain {
                return Err("An owned presentation has unknown mutation delivery; its courier is retained without retry.".into());
            }
            if !remove_owned_placement(&mut doc, pane) {
                return Err("Owned entry could not be removed from its ordinary arrangement projection. Courier retained; no substitute target used.".into());
            }
        }
        client.with_control(|control| {
            if !super::ownership::cleanup_control_current(&r.scope, control) { return Err("Original cleanup epoch/authority changed before handoff.".into()); }
            if !r.panes.iter().all(|pane| super::ownership::cleanup_entry_matches(&r.scope, pane, control)) {
                return Err("Owned presentation identity changed before cleanup handoff; no mutation was sent.".into());
            }
            control.replace_arrangement(r.scope.session, &doc).map(Some).map_err(|why| format!("Owned cleanup was not queued: {why}"))
        })
    }

    fn observe_cleanup_panes(&self, r: &mut Retirement) -> bool {
        for pane in &mut r.panes {
            if pane.identity.is_none() {
                let Some(identity) = self.cleanup_pane_identity(&r.scope, pane) else {
                    return false;
                };
                pane.identity = Some(identity);
            }
        }
        // A replaced/gone execution or entry is not ours to mutate. The concrete
        // lease has already been retired, so never close the replacement by ID.
        r.panes.retain(|pane| {
            self.cleanup_pane_identity(&r.scope, pane)
                .as_ref()
                .zip(pane.identity.as_ref())
                .is_some_and(|(current, captured)| {
                    super::ownership::same_placement(current, captured)
                })
        });
        true
    }

    fn request_cleanup_arrangement(r: &mut Retirement, client: &Client) {
        if r.requested_arrangement {
            return;
        }
        r.requested_arrangement = true;
        client.with_control(|control| {
            if super::ownership::cleanup_control_current(&r.scope, control) {
                let _ = control.fetch_arrangement(r.scope.arrangement);
            }
        });
    }

    pub(super) fn retire_plugin_spawn_answer(
        &mut self,
        client: &Client,
        request: u32,
        outcome: &phux_client_runtime::control::TerminalCreationOutcome,
    ) -> bool {
        let Some(r) = self.plugins.retiring.iter_mut().find(|r| {
            owns_client(&r.scope, client)
                && matches!(r.pending, Some(RetiredPending::Spawn(id)) if id == request)
        }) else {
            return false;
        };
        r.pending = None;
        if !matches!(
            outcome,
            phux_client_runtime::control::TerminalCreationOutcome::Refused { .. }
        ) {
            r.unresolved.push(super::UnresolvedCreation {
                request,
                outcome: outcome.clone(),
            });
            self.plugins.actions.note("Retired native creation has no immutable execution witness; courier remains pinned. No numeric-handle cleanup was attempted.".into());
        }
        self.connection.spawn_servers.remove(&request);
        true
    }

    pub(super) fn retire_plugin_layout_answer(
        &mut self,
        client: &Client,
        operation: OperationId,
        outcome: &OrgOutcome,
    ) -> bool {
        let Some(r) = self.plugins.retiring.iter_mut().find(|r| owns_client(&r.scope, client) && (r.cleanup == Some(operation) || matches!(r.pending, Some(RetiredPending::Layout { operation: id, .. }) if id == operation))) else { return false };
        if r.cleanup == Some(operation) {
            if outcome.succeeded() {
                r.cleanup = None;
                r.blocked = false;
                r.panes.clear();
            } else {
                r.blocked = true;
                self.plugins.actions.note(format!(
                    "Owned cleanup unresolved: {outcome:?}. Courier retained; no automatic retry."
                ));
            }
            return true;
        }
        settle_retired_pending(r, outcome);
        true
    }

    /// The feature registry paints a non-input surface over an exact retiring
    /// entry while an asynchronous unmount is pending. Another execution with
    /// the same numeric handle is never covered.
    pub(crate) fn plugin_presentation_retiring(&self, resource: &ResourceId) -> bool {
        self.plugins.retiring.iter().any(|r| {
            r.panes.iter().any(|pane| {
                &pane.resource == resource
                    && pane.identity.as_ref().is_some_and(|expected| {
                        self.cleanup_pane_identity(&r.scope, pane)
                            .as_ref()
                            .is_some_and(|current| {
                                super::ownership::same_placement(expected, current)
                            })
                    })
            })
        })
    }

    pub(super) fn plugin_retirement_capacity(&mut self) -> bool {
        if self.plugins.retiring.len() + self.plugins.actions.retired.len() < super::MAX_RETIREMENTS
        {
            return true;
        }
        self.say(NoticeKind::Error, "Too many retired extensions still await exact cleanup evidence. Inspect Extension Diagnostics; no new invocation was launched.");
        false
    }
}

fn take_pending(d: &mut Dialogue, popup: Option<u32>) -> Option<RetiredPending> {
    match d.waiting.take() {
        Some(Waiting::Open { spawn, .. }) => Some(RetiredPending::Spawn(spawn)),
        Some(Waiting::Layout {
            operation, value, ..
        }) => Some(RetiredPending::Layout {
            operation,
            value,
            closing: d.closing.take(),
        }),
        _ => popup.map(RetiredPending::Spawn),
    }
}

fn settle_retired_pending(r: &mut Retirement, outcome: &OrgOutcome) {
    if matches!(outcome, OrgOutcome::Unknown { .. }) {
        r.blocked = true;
        return;
    }
    let Some(RetiredPending::Layout { value, closing, .. }) = r.pending.take() else {
        return;
    };
    let remove = match value {
        phux_plugin::wire::EffectValue::Opened { handle } if !outcome.succeeded() => Some(handle),
        phux_plugin::wire::EffectValue::Closed if outcome.succeeded() => closing,
        _ => None,
    };
    if let Some(handle) = remove {
        r.panes.retain(|pane| pane.handle != handle);
    }
}

fn owns_client(scope: &Scope, client: &Client) -> bool {
    scope
        .client
        .upgrade()
        .is_some_and(|owner| std::ptr::eq(owner.as_ref(), client))
}

/// Ordinary close refuses the final pane to protect terminal execution. Here
/// ownership is a presentation entry: an exact owned final leaf may be unmounted
/// into an empty arrangement, without terminating or detaching any resource.
pub(super) fn remove_owned_placement(doc: &mut ArrangementDoc, pane: &OwnedPane) -> bool {
    if doc.close_pane(&pane.resource).is_ok() {
        return true;
    }
    let Some(group) = doc.groups.iter_mut().find(|g| Some(g.id) == pane.group) else {
        return false;
    };
    if !matches!(group.state.tree.as_ref(), Some(LayoutNode::Leaf(resource)) if *resource == pane.resource)
    {
        return false;
    }
    group.state.tree = None;
    group.state.focus = None;
    doc.prune_empty_groups();
    true
}

//! Presentation ownership is a concrete view lease plus exact execution/entry
//! evidence, never a reusable pane number or permission to kill a process.
use super::{Dialogue, OwnedPane, Scope};
use crate::desk::Desk;
use phux_client_runtime::Client;

impl Desk {
    pub(super) fn plugin_pane_identity(
        &self,
        d: &Dialogue,
        pane: &OwnedPane,
    ) -> Option<phux_plugin::ActionTarget> {
        let client = self.connection.client.as_ref()?;
        client.with_control(|control| {
            if !super::session::matches_dialogue_control(d, control)
                || !super::execution::pane_birth_current(d, pane, control)
            {
                return None;
            }
            if control
                .organization()
                .resource_by_live(&pane.resource)
                .is_none_or(|record| record.session != d.scope.session)
            {
                return None;
            }
            let target = super::capture_target(control, Some(&pane.resource), pane.group);
            complete_presentation(target, pane.overlay)
        })
    }

    pub(super) fn plugin_pane_owned(&self, d: &Dialogue, pane: &OwnedPane) -> bool {
        pane.identity.as_ref().is_some_and(|identity| {
            self.plugin_pane_identity(d, pane)
                .as_ref()
                .is_some_and(|current| same_placement(identity, current))
        })
    }

    pub(super) fn plugin_presentations_current(&self, d: &Dialogue) -> bool {
        d.owned.iter().all(|pane| {
            if pane.identity.is_none() || d.closing.as_deref() == Some(pane.handle.as_str()) {
                return true;
            }
            let view_live = !pane.overlay
                || pane.view.is_some_and(|v| {
                    d.scope
                        .client
                        .upgrade()
                        .and_then(|c| c.view_generation(v))
                        .is_some()
                });
            self.plugin_pane_owned(d, pane) && view_live
        })
    }

    /// Cleanup owns the sidecar entry, not the original anchor's execution.
    /// It can withdraw that exact entry after a session selection/catalog change,
    /// but never across a connection epoch, route, namespace or authority change.
    pub(super) fn plugin_cleanup_current(&self, scope: &Scope) -> bool {
        if self.connection.namespace() != scope.namespace || self.machines.current != scope.route {
            return false;
        }
        let Some(client) = self
            .connection
            .client
            .as_ref()
            .filter(|client| scope.owns(client))
        else {
            return false;
        };
        client.with_control(|control| cleanup_control_current(scope, control))
    }

    pub(super) fn cleanup_pane_identity(
        &self,
        scope: &Scope,
        pane: &OwnedPane,
    ) -> Option<phux_plugin::ActionTarget> {
        if !self.plugin_cleanup_current(scope) {
            return None;
        }
        self.connection
            .client
            .as_ref()?
            .with_control(|control| cleanup_identity(scope, pane, control))
    }

    pub(super) fn close_plugin_pane(&mut self, d: &Dialogue, pane: &OwnedPane) {
        let Some(client) = d.scope.client.upgrade() else {
            return;
        };
        if pane.overlay
            && self.connection.owns_client(&client)
            && self.connection.popup.owned_by(d.serial)
        {
            self.close_popup(&client, false);
            return;
        }
        self.detach_plugin_pane(&d.scope, pane, &client);
    }

    pub(super) fn detach_plugin_pane(&mut self, scope: &Scope, pane: &OwnedPane, client: &Client) {
        let Some(view) = pane.view else { return };
        if !self.connection.owns_client(client) {
            let _ = client.destroy_view(view);
            return;
        }
        self.forget_zoom(std::slice::from_ref(&pane.resource));
        let showing = self
            .connection
            .shown
            .as_ref()
            .is_some_and(|s| s.resource == pane.resource && s.view == Some(view));
        if showing {
            self.connection.shown = None;
            if self
                .connection
                .wanted
                .as_ref()
                .is_some_and(|(resource, _)| *resource == pane.resource)
            {
                self.connection.wanted = None;
            }
            if self.connection.wanted.is_none()
                && self.plugin_connection_current(scope)
                && let Some(name) = scope.target.session_name.as_deref()
            {
                self.show(&scope.resource, name);
            }
        }
        if self.connection.others.get(&pane.resource) == Some(&Some(view)) {
            self.connection.others.remove(&pane.resource);
        }
        let _ = client.destroy_view(view);
    }

    pub(super) fn settle_plugin_close(
        &mut self,
        d: &mut Dialogue,
        outcome: &phux_client_core::org_ops::OrgOutcome,
    ) {
        let Some(handle) = d.closing.take() else {
            return;
        };
        let Some(at) = d.owned.iter().position(|p| p.handle == handle) else {
            return;
        };
        if outcome.succeeded() {
            let pane = d.owned.remove(at);
            super::execution::withdraw(&mut d.creations, &pane.resource);
            if let Some(client) = d.scope.client.upgrade() {
                self.detach_plugin_pane(&d.scope, &pane, &client);
            }
        } else if matches!(
            outcome,
            phux_client_core::org_ops::OrgOutcome::Unknown { .. }
        ) {
            d.owned[at].uncertain = true;
        }
    }

    pub(super) fn close_plugin_presentations(&mut self, d: &mut Dialogue) {
        for note in d.failures.drain(..) {
            self.plugins.actions.note(note);
        }
        self.begin_plugin_retirement(d);
    }
}

/// The captured runtime owner can finish retirement after Desk disappears. This
/// does not admit a new callback or consult another window/current selection.
pub(super) fn cleanup_identity(
    scope: &Scope,
    pane: &OwnedPane,
    control: &phux_client_runtime::control::ControlPlane,
) -> Option<phux_plugin::ActionTarget> {
    if !cleanup_control_current(scope, control) {
        return None;
    }
    if control
        .organization()
        .resource_by_live(&pane.resource)
        .is_none_or(|record| record.session != scope.session)
    {
        return None;
    }
    let target = super::capture_target_in_session(
        control,
        Some(&pane.resource),
        pane.group,
        scope.target.session_handle,
    );
    if target.session != scope.target.session {
        return None;
    }
    complete_presentation(target, pane.overlay)
}

pub(super) fn cleanup_control_current(
    scope: &Scope,
    control: &phux_client_runtime::control::ControlPlane,
) -> bool {
    control.status() == phux_client_runtime::control::Status::Attached
        && control.connection_epoch() == scope.epoch
        && control
            .attached_client_id()
            .map(phux_protocol::ClientId::get)
            == scope.invoking
        && control.organization().is_live()
        && control.organization().authority().map(|a| a.to_string()) == scope.target.authority
}

pub(super) fn cleanup_entry_matches(
    scope: &Scope,
    pane: &OwnedPane,
    control: &phux_client_runtime::control::ControlPlane,
) -> bool {
    if !cleanup_control_current(scope, control) {
        return false;
    }
    if control
        .organization()
        .resource_by_live(&pane.resource)
        .is_none_or(|record| record.session != scope.session)
    {
        return false;
    }
    let current = super::capture_target_in_session(
        control,
        Some(&pane.resource),
        pane.group,
        scope.target.session_handle,
    );
    pane.identity
        .as_ref()
        .is_some_and(|expected| same_placement(expected, &current))
}

fn complete_presentation(
    target: phux_plugin::ActionTarget,
    overlay: bool,
) -> Option<phux_plugin::ActionTarget> {
    let _ = (
        target.resource.as_ref()?,
        target.activation?,
        target.instance.as_ref()?,
    );
    if !overlay && target.entry.is_none() {
        return None;
    }
    Some(target)
}

pub(super) fn same_placement(
    left: &phux_plugin::ActionTarget,
    right: &phux_plugin::ActionTarget,
) -> bool {
    // Session names are display facts, not authority. All durable/execution and
    // connection-relative placement dimensions must still match exactly.
    (
        &left.authority,
        &left.session,
        left.session_handle,
        &left.resource,
        &left.resource_handle,
        left.activation,
        &left.instance,
        &left.arrangement,
        &left.group,
        &left.entry,
    ) == (
        &right.authority,
        &right.session,
        right.session_handle,
        &right.resource,
        &right.resource_handle,
        right.activation,
        &right.instance,
        &right.arrangement,
        &right.group,
        &right.entry,
    )
}

//! Presentation ownership is a concrete view lease plus exact execution/entry
//! evidence, never a reusable pane number or permission to kill a process.
use super::{Dialogue, OwnedPane};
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
            if !super::session::matches_control(&d.scope, control) {
                return None;
            }
            let target = super::capture_target(control, Some(&pane.resource), pane.group);
            let _ = (
                target.resource.as_ref()?,
                target.activation?,
                target.instance.as_ref()?,
            );
            if !pane.overlay && target.entry.is_none() {
                return None;
            }
            Some(target)
        })
    }

    pub(super) fn plugin_pane_owned(&self, d: &Dialogue, pane: &OwnedPane) -> bool {
        pane.identity.is_some() && self.plugin_pane_identity(d, pane) == pane.identity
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

    pub(super) fn close_plugin_pane(&mut self, d: &Dialogue, pane: &OwnedPane) {
        let Some(client) = d.scope.client.upgrade() else {
            return;
        };
        if !self.connection.owns_client(&client) {
            if let Some(view) = pane.view {
                let _ = client.destroy_view(view);
            }
            return;
        }
        if pane.overlay {
            if self.connection.popup.owned_by(d.serial) {
                self.close_popup(&client, false);
            }
            return;
        }
        if !pane.uncertain
            && d.closing.as_deref() != Some(pane.handle.as_str())
            && self.plugin_scope_current(&d.scope)
            && self.plugin_pane_owned(d, pane)
            && let Some((session, mut doc)) = self.arrangement(&client)
            && doc.close_pane(&pane.resource).is_ok()
        {
            let _ = self.submit_plugin_arrangement(d, &client, session, &doc);
        }
        self.detach_plugin_pane(d, pane, &client);
    }

    pub(super) fn detach_plugin_pane(&mut self, d: &Dialogue, pane: &OwnedPane, client: &Client) {
        let Some(view) = pane.view else { return };
        let showing = self
            .connection
            .shown
            .as_ref()
            .is_some_and(|s| s.resource == pane.resource && s.view == Some(view));
        if showing {
            self.connection.shown = None;
            self.connection.wanted = None;
            self.connection.zoomed = None;
            if self.plugin_scope_current(&d.scope)
                && let Some(name) = d.scope.target.session_name.as_deref()
            {
                self.show(&d.scope.resource, name);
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
            if let Some(client) = d.scope.client.upgrade() {
                self.detach_plugin_pane(d, &pane, &client);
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
        for pane in std::mem::take(&mut d.owned) {
            self.close_plugin_pane(d, &pane);
        }
        if let Some(client) = self.connection.client.clone()
            && d.scope.owns(&client)
            && self.connection.popup.owned_by(d.serial)
        {
            self.close_popup(&client, false);
        }
    }
}

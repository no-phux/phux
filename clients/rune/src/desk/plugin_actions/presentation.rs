//! Manifest-only launches and invocation-owned presentation handles.
use super::effects::{refused, success};
use super::{Dialogue, OwnedPane, Waiting};
use crate::desk::Desk;
use phux_client_core::layout::{SplitDir, split_at};
use phux_client_core::org_ops::OrgOutcome;
use phux_client_runtime::Client;
use phux_client_runtime::control::SpawnRequest;
use phux_plugin::catalog::Contribution;
use phux_plugin::wire::{EffectResult, EffectValue, PluginPanePlacement};
use phux_protocol::ids::{OperationId, ResourceId};

impl Desk {
    pub(super) fn plugin_open(
        &mut self,
        d: &mut Dialogue,
        id: u64,
        pane: &str,
        placement: PluginPanePlacement,
    ) -> bool {
        let declared = self.plugins.actions.snapshot.as_ref().and_then(|s| {
            s.entries.iter().find(|e| {
                e.id.plugin == d.scope.plugin
                    && e.id.local == pane
                    && matches!(e.contribution, Contribution::Pane(_))
            })
        });
        let Some(entry) = declared else {
            return d.reply(id, refused("Pane is not declared by this plugin."));
        };
        let Contribution::Pane(pane) = &entry.contribution else {
            return false;
        };
        if d.scope.resource.host().is_some() {
            return d.reply(
                id,
                refused("Declared pane launch on satellite anchors is unavailable."),
            );
        }
        if d.scope.target.transport.as_deref() != Some("uds")
            || d.scope.target.route.as_deref() != Some("local")
        {
            return d.reply(id, refused("Declared pane packages are local to this client; a remote server cannot execute this package path."));
        }
        let context = match serde_json::to_string(&d.scope.context) {
            Ok(context) => context,
            Err(why) => {
                return d.reply(
                    id,
                    refused(format!("Captured pane context could not be encoded: {why}")),
                );
            }
        };
        let state = phux_plugin::paths::default_plugin_state_dir(&d.scope.plugin);
        let request = SpawnRequest {
            command: Some(pane.command.clone()),
            cwd: Some(entry.plugin_root.to_string_lossy().into_owned()),
            env: Some(vec![
                ("PHUX_PLUGIN_ID".into(), d.scope.plugin.clone()),
                ("PHUX_PLUGIN_PANE_ID".into(), pane.id.clone()),
                ("PHUX_ACTION_CONTEXT".into(), context),
                (
                    "PHUX_PLUGIN_ROOT".into(),
                    entry.plugin_root.to_string_lossy().into_owned(),
                ),
                (
                    "PHUX_PLUGIN_STATE".into(),
                    state.to_string_lossy().into_owned(),
                ),
            ]),
            session_id: d.scope.target.session_handle,
            initial_size: self.tab_spawn_size(),
        };
        if placement == PluginPanePlacement::Overlay {
            let title = pane.title.clone();
            if !self.declared_popup(d.serial, title, request) {
                return d.reply(id, refused("A popup is already open."));
            }
            d.waiting = Some(Waiting::Overlay { request: id });
            return true;
        }
        let Some(client) = self.connection.client.clone() else {
            return d.reply(id, refused("Disconnected."));
        };
        let submission = client.with_control(|control| {
            super::session::matches_control(&d.scope, control)
                .then(|| control.submit_spawn(request))
        });
        match submission.and_then(|submission| self.accept_spawn(submission)) {
            Some(spawn) => {
                d.waiting = Some(Waiting::Open {
                    request: id,
                    spawn,
                    placement,
                });
                true
            }
            None => d.reply(id, refused("Declared pane was not queued.")),
        }
    }

    pub(super) fn poll_plugin_presentation(&mut self, d: &mut Dialogue) -> bool {
        match d.waiting.as_ref() {
            Some(Waiting::Visible { .. }) => self.plugin_pane_visible(d),
            Some(Waiting::Overlay { .. }) => self.plugin_overlay_visible(d),
            _ => true,
        }
    }

    fn plugin_overlay_visible(&self, d: &mut Dialogue) -> bool {
        let Some(Waiting::Overlay { request }) = d.waiting else {
            return true;
        };
        if !self.connection.popup.owned_by(d.serial) {
            d.waiting = None;
            return d.reply(
                request,
                EffectResult::Cancelled {
                    reason: "Owned popup closed before opening.".into(),
                },
            );
        }
        let Some(resource) = self.connection.popup.terminal().cloned() else {
            return true;
        };
        let Some(view) = self.connection.popup.view_of(&resource) else {
            return true;
        };
        if self
            .connection
            .client
            .as_ref()
            .and_then(|c| c.view_generation(view))
            .is_none()
        {
            return true;
        }
        let mut pane = OwnedPane {
            handle: d.handle(),
            resource,
            overlay: true,
            group: None,
            identity: None,
            uncertain: false,
            view: Some(view),
            zoomed: false,
        };
        let Some(identity) = self.plugin_pane_identity(d, &pane) else {
            return true;
        };
        pane.identity = Some(identity);
        let handle = pane.handle.clone();
        d.owned.push(pane);
        d.waiting = None;
        d.reply(request, success(EffectValue::Opened { handle }))
    }

    fn plugin_pane_visible(&mut self, d: &mut Dialogue) -> bool {
        let Some(Waiting::Visible { request, handle }) = d.waiting.as_ref() else {
            return true;
        };
        let request = *request;
        let Some(pane) = d.owned.iter().find(|p| p.handle == *handle) else {
            return false;
        };
        let Some(identity) = self.plugin_pane_identity(d, pane) else {
            return true;
        };
        let resource = pane.resource.clone();
        let zoomed = pane.zoomed;
        let view = self
            .connection
            .shown
            .as_ref()
            .filter(|s| s.resource == pane.resource)
            .and_then(|s| s.view)
            .or_else(|| {
                self.connection
                    .others
                    .get(&pane.resource)
                    .copied()
                    .flatten()
            });
        if view
            .and_then(|v| self.connection.client.as_ref()?.view_generation(v))
            .is_none()
        {
            let requested = self
                .connection
                .wanted
                .as_ref()
                .is_some_and(|(id, _)| *id == resource);
            if !requested && let Some(name) = d.scope.target.session_name.as_deref() {
                self.show(&resource, name);
                if zoomed {
                    self.connection.zoomed = Some(resource);
                }
            }
            return true;
        }
        let handle = pane.handle.clone();
        if let Some(pane) = d.owned.iter_mut().find(|p| p.handle == handle) {
            pane.identity = Some(identity);
            pane.view = view;
        }
        d.waiting = None;
        d.reply(request, success(EffectValue::Opened { handle }))
    }

    pub(in crate::desk) fn plugin_spawned(
        &mut self,
        client: &Client,
        spawn_id: u32,
        resource: Option<&ResourceId>,
        error: Option<&str>,
    ) -> bool {
        let Some(mut d) = self.plugins.dialogue.take() else {
            return false;
        };
        let Some(Waiting::Open {
            request,
            spawn,
            placement,
        }) = d.waiting
        else {
            self.plugins.dialogue = Some(d);
            return false;
        };
        if spawn != spawn_id {
            self.plugins.dialogue = Some(d);
            return false;
        }
        self.connection.spawn_servers.remove(&spawn_id);
        d.waiting = None;
        let result = if !self.connection.owns_client(client) || !self.plugin_scope_current(&d.scope)
        {
            Some(EffectResult::Stale {
                reason: "Pane launch scope retired.".into(),
            })
        } else if let Some(resource) = resource {
            self.place_plugin_pane(&mut d, request, resource, placement)
        } else {
            Some(refused(error.unwrap_or("Declared pane launch failed.")))
        };
        let keep = result.is_none_or(|result| d.reply(request, result));
        if keep {
            self.plugins.dialogue = Some(d);
        } else {
            self.close_plugin_presentations(&mut d);
        }
        true
    }

    fn place_plugin_pane(
        &mut self,
        d: &mut Dialogue,
        request: u64,
        resource: &ResourceId,
        placement: PluginPanePlacement,
    ) -> Option<EffectResult> {
        let client = self.connection.client.clone()?;
        let Some((session, mut doc)) = self.arrangement(&client) else {
            return Some(refused(
                "Captured arrangement unavailable after spawn; execution may exist, do not retry blindly.",
            ));
        };
        match placement {
            PluginPanePlacement::Split => {
                let Some(group) = doc.groups.iter_mut().find(|g| g.id == d.scope.group) else {
                    return Some(refused("Captured group is missing."));
                };
                let Some(tree) = group.state.tree.as_ref() else {
                    return Some(refused("Captured tree is missing."));
                };
                group.state.tree =
                    match split_at(tree, &d.scope.resource, resource, SplitDir::Horizontal, 0.5) {
                        Ok(tree) => Some(tree),
                        Err(_) => return Some(refused("Captured anchor is no longer placed.")),
                    };
            }
            PluginPanePlacement::Tab | PluginPanePlacement::Zoomed => {
                doc.add_group("Plugin".into(), resource.clone());
            }
            PluginPanePlacement::Overlay => return Some(refused("Unexpected overlay placement.")),
        }
        let group =
            doc.groups
                .iter()
                .find(|g| {
                    g.state.tree.as_ref().is_some_and(|tree| {
                        phux_client_core::layout::leaves(tree).contains(resource)
                    })
                })
                .map(|g| g.id);
        let handle = d.handle();
        d.owned.push(OwnedPane {
            handle: handle.clone(),
            resource: resource.clone(),
            overlay: false,
            group,
            identity: None,
            uncertain: false,
            view: None,
            zoomed: placement == PluginPanePlacement::Zoomed,
        });
        match self.submit_plugin_arrangement(d, &client, session, &doc) {
            Ok(operation) => {
                d.waiting = Some(Waiting::Layout {
                    request,
                    operation,
                    value: EffectValue::Opened { handle },
                });
                None
            }
            Err(why) => Some(refused(format!(
                "Pane execution exists but presentation was refused: {why:?}"
            ))),
        }
    }

    pub(super) fn plugin_close(&mut self, d: &mut Dialogue, request: u64, handle: &str) -> bool {
        let Some(at) = d.owned.iter().position(|p| p.handle == handle) else {
            return d.reply(request, refused("Handle is not owned by this invocation."));
        };
        if d.owned[at].uncertain {
            return d.reply(
                request,
                EffectResult::UnknownDelivery {
                    reason:
                        "Previous presentation mutation has unknown delivery; do not retry blindly."
                            .into(),
                },
            );
        }
        if !self.plugin_pane_owned(d, &d.owned[at]) {
            return d.reply(
                request,
                refused("Owned presentation identity is missing or changed."),
            );
        }
        if d.owned[at].overlay {
            let pane = d.owned.remove(at);
            self.close_plugin_pane(d, &pane);
            return d.reply(request, success(EffectValue::Closed));
        }
        let Some(client) = self.connection.client.clone() else {
            return d.reply(request, refused("Disconnected."));
        };
        let Some((session, mut doc)) = self.arrangement(&client) else {
            return d.reply(request, refused("Captured arrangement unavailable."));
        };
        if doc.close_pane(&d.owned[at].resource).is_err() {
            return d.reply(
                request,
                refused("Owned placement is not observed in the arrangement."),
            );
        }
        match self.submit_plugin_arrangement(d, &client, session, &doc) {
            Ok(operation) => {
                d.closing = Some(handle.to_owned());
                d.waiting = Some(Waiting::Layout {
                    request,
                    operation,
                    value: EffectValue::Closed,
                });
                true
            }
            Err(why) => d.reply(request, refused(format!("Close not submitted: {why:?}"))),
        }
    }

    pub(super) fn submit_plugin_arrangement(
        &mut self,
        d: &Dialogue,
        client: &Client,
        session: phux_protocol::ids::SessionKey,
        doc: &phux_client_core::layout::ArrangementDoc,
    ) -> Result<OperationId, String> {
        let operation = client.with_control(|control| {
            if !super::session::matches_control(&d.scope, control) {
                return Err("Captured layout scope changed.".to_owned());
            }
            control
                .replace_arrangement(session, doc)
                .map_err(|e| e.to_string())
        })?;
        self.connection.layout_ops.insert(operation);
        Ok(operation)
    }

    pub(in crate::desk) fn plugin_layout_outcome(
        &mut self,
        operation: OperationId,
        outcome: &OrgOutcome,
    ) -> bool {
        let Some(mut d) = self.plugins.dialogue.take() else {
            return false;
        };
        let Some(Waiting::Layout {
            operation: pending, ..
        }) = d.waiting.as_ref()
        else {
            self.plugins.dialogue = Some(d);
            return false;
        };
        if *pending != operation {
            self.plugins.dialogue = Some(d);
            return false;
        }
        let Some(Waiting::Layout { request, value, .. }) = d.waiting.take() else {
            unreachable!()
        };
        let result = self.settle_plugin_layout(&mut d, request, value, outcome);
        if result.is_none_or(|result| d.reply(request, result)) {
            self.plugins.dialogue = Some(d);
        } else {
            self.close_plugin_presentations(&mut d);
        }
        true
    }

    fn settle_plugin_layout(
        &mut self,
        d: &mut Dialogue,
        request: u64,
        value: EffectValue,
        outcome: &OrgOutcome,
    ) -> Option<EffectResult> {
        if !self.plugin_scope_current(&d.scope) {
            return Some(EffectResult::Stale {
                reason: "Layout scope retired.".into(),
            });
        }
        if outcome.succeeded()
            && let EffectValue::Opened { handle } = &value
        {
            d.waiting = Some(Waiting::Visible {
                request,
                handle: handle.clone(),
            });
            return None;
        }
        self.settle_plugin_close(d, outcome);
        Some(match outcome {
            OrgOutcome::Unknown { reason } => EffectResult::UnknownDelivery {
                reason: reason.clone(),
            },
            _ if outcome.succeeded() => success(value),
            _ => refused(format!("Layout rejected: {outcome:?}")),
        })
    }
}

//! Desktop palette actions and the window's plugin surfaces: the `Desk`
//! side of `features::plugins`. The window captures context; workers only
//! run local, configured programs and never hold a connection or a view.

use std::time::Duration;

use phux_client_core::layout::wire::unique_entry_for_target;
use phux_client_runtime::control::{ControlPlane, Status};
use phux_plugin::{ActionContext, ActionSource, ActionTarget, ConfiguredAction};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{ArrangementOwner, EntryTarget, ResourceRecord};

use crate::features::plugins::{
    Catalog, catalog as contributions,
    dialogue::{
        Birth, Courier, Creation, Dialogue, ExecutionOwnership, NativePlan, OwnedPane, Preparing,
        Prompt, ResolveStatus, Scope, UnresolvedCreation, Waiting,
    },
    receive,
    retirement::{MAX_RETIREMENTS, Pending as RetiredPending, Retirement},
    worker,
};

use super::{Desk, NoticeKind};

mod birth;
mod courier;
mod creation;
mod effects;
mod execution;
mod health;
mod legacy;
mod native;
mod native_cleanup;
mod ownership;
mod pane_command;
mod presentation;
mod reads;
mod retirement;
mod session;
mod shutdown;
mod ui_scope;

/// The wake that looks at plugin actions again.
const ACTIONS_WAKE: rune::WakeKey = rune::WakeKey::new(0x706c_7567_6163_7473);

impl Desk {
    pub(super) fn refresh_plugin_actions(&mut self) {
        if self.plugins.actions.loading.is_some() || self.native.is_some() {
            return;
        }
        let path = self.plugins.actions.config.clone();
        let generation = self
            .plugins
            .actions
            .snapshot
            .as_ref()
            .map_or(1, |s| s.generation + 1);
        match worker(self.waker.clone(), move || {
            contributions::Loaded::read(&path, generation)
        }) {
            Ok(receiver) => self.plugins.actions.loading = Some(receiver),
            Err(why) => self.say(NoticeKind::Error, why),
        }
    }

    /// Run an action the palette picked.
    pub(super) fn run_plugin_action(&mut self, action: ConfiguredAction, generation: u64) {
        if self.plugins.actions.snapshot.as_ref().map(|s| s.generation) != Some(generation) {
            return self.say(
                NoticeKind::Info,
                "Plugin palette row retired; choose from the current catalog.",
            );
        }
        self.run_plugin_action_as(action, ActionSource::RunePalette);
    }

    /// Run one enabled plugin's action off the window's thread, with the
    /// context captured now; `source` says what asked (the palette, or a
    /// plugin's own UI from a press).
    pub(crate) fn run_plugin_action_as(&mut self, action: ConfiguredAction, source: ActionSource) {
        if self.plugins.actions.running.is_some() || self.plugins.dialogue.is_some() {
            return self.say(NoticeKind::Info, "A plugin action is already running.");
        }
        let Some((_, declaration)) = self
            .plugins
            .actions
            .snapshot
            .as_ref()
            .and_then(|s| s.action(&action.plugin, &action.id))
        else {
            return self.say(
                NoticeKind::Error,
                "Plugin action is no longer in the active catalog.",
            );
        };
        let protocol = declaration.protocol;
        let request = phux_plugin::PluginActionRequest {
            plugin_id: action.plugin,
            action_id: action.id,
            cwd: None,
            timeout: Some(Duration::from_secs(30)),
            context: self.capture_plugin_context(source),
        };
        if protocol == phux_config::plugin::ActionProtocol::StdioV1 {
            return self.start_plugin_dialogue(request);
        }
        self.start_plugin_legacy(request);
    }

    /// Actions finished and catalogs loaded; sections and widgets read again
    /// when config.toml changes, and what the widgets printed. True when
    /// anything on screen changed. A hidden window, the phone and the
    /// embedded iOS host run no plugin surfaces.
    pub(super) fn pump_plugins(&mut self, tx: &mut rune::Tx) -> bool {
        let native_desktop = self.native.is_none() && self.phone.is_none();
        if !cfg!(test) && native_desktop && self.clock - self.plugins.actions.checked >= 1.0 {
            self.plugins.actions.checked = self.clock;
            self.refresh_plugin_actions();
        }
        if !cfg!(test) && native_desktop {
            // Keyed: one deadline that each poll moves. A plain `wake_after`
            // here left one deadline per poll, so every frame of an
            // animation came back as a frame a second later, for ever.
            tx.wake_after_key(ACTIONS_WAKE, Duration::from_secs(1));
        }
        let actions = self.pump_plugin_actions();
        let dialogue = self.pump_plugin_dialogue();
        let retired = self.pump_plugin_retirements();
        self.wake_plugin_owners(tx);
        let exits = self.plugins.surfaces.exits_moved(self.activities.exits());
        actions | dialogue | retired | exits | self.plugins.surfaces.pump()
    }

    /// Continue observing actual owners after their foreground action retires.
    fn wake_plugin_owners(&self, tx: &mut rune::Tx) {
        if self.plugins.dialogue.is_some() || self.plugins.actions.running.is_some() {
            tx.wake_after(Duration::from_millis(16));
        } else if self.plugins.retiring.iter().any(|r| !r.completed)
            || !self.plugins.actions.retired.is_empty()
        {
            tx.wake_after(Duration::from_millis(100));
        } else if !self.plugins.retiring.is_empty() {
            tx.wake_after(Duration::from_secs(1));
        }
    }

    pub(super) fn pump_plugin_actions(&mut self) -> bool {
        // The catalog is read again every second: only a different one is news,
        // or an idle window lays out and paints once a second for nothing.
        let changed = receive(&mut self.plugins.actions.loading)
            .is_some_and(|result| self.install_action_catalog(result));
        self.pump_plugin_legacy() | changed
    }

    /// Install `result` if it differs from the catalog in use. True when
    /// anything a person can see changed.
    fn install_action_catalog(&mut self, result: Catalog) -> bool {
        let picked = (self.palette_open && self.palette_picked != 0)
            .then(|| self.palette_target(None))
            .flatten();
        let loaded = match self.admit_plugin_catalog(result) {
            Ok(loaded) => loaded,
            Err(changed) => return changed,
        };
        self.retire_plugin_dialogue("Plugin catalog replaced.");
        self.retire_plugin_legacy();
        self.plugins.actions.catalog = contributions::actions(&loaded.snapshot);
        self.plugins.actions.links = contributions::links(&loaded.snapshot);
        self.plugins.surfaces.install(
            contributions::surfaces(&loaded.snapshot),
            self.waker.clone(),
        );
        for note in contributions::diagnostics(&loaded.snapshot) {
            self.plugins.actions.note(note);
        }
        self.features.keys = loaded.keys;
        self.plugins.actions.snapshot = Some(loaded.snapshot);
        self.rehover();
        if let Some(picked) = picked {
            self.palette_picked = self
                .palette_rows()
                .iter()
                .position(|hit| same_target(&hit.item.target, &picked))
                .unwrap_or_default();
        }
        true
    }

    /// The catalog to install, or whether turning it away changed anything
    /// (false only for the same catalog again, with no rejection to clear).
    fn admit_plugin_catalog(&mut self, result: Catalog) -> Result<contributions::Loaded, bool> {
        let loaded = match result {
            Ok(loaded) => loaded,
            Err(why) => {
                self.plugins.actions.rejected = None;
                self.plugins.actions.rejected_reason = Some(why.chars().take(512).collect());
                self.plugins.actions.note(why.clone());
                self.say(NoticeKind::Error, why);
                return Err(true);
            }
        };
        let unchanged = self.plugins.actions.snapshot.as_ref().is_some_and(|old| {
            old.entries == loaded.snapshot.entries
                && old.rows == loaded.snapshot.rows
                && old.manifests == loaded.snapshot.manifests
        });
        if unchanged && self.features.keys == loaded.keys {
            let cleared = self.plugins.actions.rejected.take().is_some()
                | self.plugins.actions.rejected_reason.take().is_some();
            return Err(cleared);
        }
        if self.plugins.actions.snapshot.is_some() && loaded.snapshot.has_errors() {
            self.plugins.actions.rejected_reason = Some(format!(
                "Rejected catalog generation {}; previous native generation retained. Configured row diagnostics contain the validation failures.",
                loaded.snapshot.generation
            ));
            self.plugins.actions.rejected = Some(loaded.snapshot);
            self.say(NoticeKind::Error, "Plugin catalog replacement rejected; previous generation retained. Open Extension Diagnostics for exact paths and reasons.");
            return Err(true);
        }
        self.plugins.actions.rejected = None;
        self.plugins.actions.rejected_reason = None;
        Ok(loaded)
    }

    /// Only coherent observations from this client incarnation are admitted.
    /// Nothing in the worker re-reads the window's selected pane or route.
    fn capture_plugin_context(&self, source: ActionSource) -> ActionContext {
        let snapshot = self.connection.client.as_ref().and_then(|client| {
            let focus = self.keyboard().map(|(id, _)| id);
            let tab = self.connection.tabs.list.iter().find(|tab| tab.active);
            client.with_control(|control| {
                if control.status() != Status::Attached
                    || control.connection_epoch() != self.connection.epoch
                {
                    return None;
                }
                let mut target = capture_target(control, focus, tab.map(|tab| tab.id));
                target.route = self.machines.current.clone().or_else(|| {
                    self.connection
                        .action_transport
                        .filter(|family| *family == "uds")
                        .map(|_| "local".to_owned())
                });
                target.transport = self
                    .connection
                    .action_transport
                    .map(|family| if family == "ws" { "websocket" } else { family })
                    .map(str::to_owned);
                let invoking = control
                    .attached_client_id()
                    .map(phux_protocol::ClientId::get);
                Some((invoking, target))
            })
        });
        let (client, target) = snapshot.unwrap_or_default();
        ActionContext::observed(source, client, target)
    }
}

#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod tests;

fn same_target(left: &crate::palette::Target, right: &crate::palette::Target) -> bool {
    match (left, right) {
        (crate::palette::Target::Extension(a, _), crate::palette::Target::Extension(b, _)) => {
            a.plugin == b.plugin && a.id == b.id
        }
        _ => left == right,
    }
}

fn capture_target(
    control: &ControlPlane,
    focus: Option<&ResourceId>,
    group: Option<[u8; 16]>,
) -> ActionTarget {
    // The pane's own session: the selected one is ahead of it during a switch.
    let session = (focus.zip(control.topology()))
        .and_then(|(focus, topology)| super::view_intent::resource_session(topology, focus))
        .or_else(|| control.selected_session());
    capture_target_in_session(control, focus, group, session)
}

fn capture_target_in_session(
    control: &ControlPlane,
    focus: Option<&ResourceId>,
    group: Option<[u8; 16]>,
    session: Option<u32>,
) -> ActionTarget {
    let org = control.organization();
    let topo = control.topology();
    let row = topo.and_then(|topo| topo.sessions.iter().find(|row| Some(row.id) == session));
    let mut target = ActionTarget {
        session_handle: session,
        session_name: row.map(|row| row.name.clone()),
        session: row.and_then(|row| row.key).map(|key| key.to_string()),
        ..ActionTarget::default()
    };
    let focus = focus.filter(|focus| {
        topo.is_some_and(|topo| topo.resources.iter().any(|row| &row.id == *focus))
            || (org.is_live() && org.resource_by_live(focus).is_some())
    });
    target.resource_handle = focus.map(ToString::to_string);
    target.satellite = focus.and_then(ResourceId::host).map(ToString::to_string);
    if !org.is_live() {
        return target;
    }
    target.authority = org.authority().map(|authority| authority.to_string());
    // Durable identity belongs to the live organization owner, not optional
    // enrichment on a separately refreshed display topology.
    let owner = session.and_then(|id| org.session_by_live(phux_protocol::ids::SessionId::new(id)));
    target.session = owner.map(|session| session.key.to_string());
    let record = focus.and_then(|focus| org.resource_by_live(focus));
    target.resource = record.map(|record| record.key.to_string());
    if let Some(activation) = record.and_then(|record| record.activation) {
        target.activation = Some(activation.id.get());
        target.instance = Some(hex_id(activation.instance.as_bytes()));
    }
    if let Some(stored) = owner
        .and_then(|row| row.arrangement)
        .and_then(|key| org.arrangement(&key))
    {
        target.arrangement = Some(stored.key.to_string());
        if let ArrangementOwner::Workspace(workspace) = stored.owner {
            target.workspace = Some(workspace.to_string());
        }
        if let Some((group, entry)) = placement(stored, group, focus, record) {
            target.group = Some(hex_id(&group));
            target.entry = Some(hex_id(&entry));
        }
    }
    target
}

fn placement(
    stored: &phux_protocol::wire::frame::ArrangementValue,
    group: Option<[u8; 16]>,
    focus: Option<&ResourceId>,
    record: Option<&ResourceRecord>,
) -> Option<([u8; 16], [u8; 16])> {
    let group = stored
        .document
        .groups
        .iter()
        .find(|candidate| Some(candidate.id) == group)?;
    let element = match focus? {
        ResourceId::Local { .. } => EntryTarget::Member(record?.key),
        ResourceId::Satellite { host, id } => EntryTarget::Satellite {
            host: host.clone(),
            id: *id,
        },
    };
    let entry = unique_entry_for_target(group, &element)?;
    Some((group.id, entry))
}

fn hex_id(bytes: &[u8; 16]) -> String {
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(32);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

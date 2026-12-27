//! Native pane/profile palette commits use the same captured scope and handles.
use super::{Dialogue, NativePlan};
use crate::desk::{Desk, NoticeKind};
use phux_plugin::catalog::{Contribution, ContributionId, ContributionKind};
use phux_plugin::wire::{EffectResult, PluginPanePlacement};

type PanePlan = Vec<(String, PluginPanePlacement)>;

fn native_panes(
    snapshot: &phux_plugin::catalog::CatalogSnapshot,
    id: &ContributionId,
) -> Result<PanePlan, String> {
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.id == *id)
        .ok_or("Contribution retired.")?;
    match &entry.contribution {
        Contribution::Pane(pane) => Ok(vec![(pane.id.clone(), pane.placement)]),
        Contribution::Profile(profile) => profile_panes(snapshot, &id.plugin, profile),
        _ => Err("Unsupported contribution kind.".into()),
    }
}

fn profile_panes(
    snapshot: &phux_plugin::catalog::CatalogSnapshot,
    plugin: &str,
    profile: &phux_config::plugin::PluginManifestProfile,
) -> Result<PanePlan, String> {
    if !profile.agents.is_empty() || !profile.events.is_empty() {
        return Err("This profile needs agent/event activation; Phux can launch pane-only profiles. The shared activation owner handles agent/event declarations.".into());
    }
    profile
        .panes
        .iter()
        .map(|role| {
            snapshot
                .entries
                .iter()
                .find_map(|e| {
                    if e.id != ContributionId::new(ContributionKind::Pane, plugin, &role.pane) {
                        return None;
                    }
                    let Contribution::Pane(pane) = &e.contribution else {
                        return None;
                    };
                    Some((pane.id.clone(), pane.placement))
                })
                .ok_or_else(|| {
                    format!(
                        "Profile pane {:?} is unavailable on this platform.",
                        role.pane
                    )
                })
        })
        .collect()
}

impl Desk {
    /// Native launch registration uses the real profile planner, not manifest counts.
    pub(crate) fn extension_launch_issue(&self, id: &ContributionId) -> Option<String> {
        let Some(snapshot) = self.plugins.actions.snapshot.as_ref() else {
            return Some("Native catalog is not installed.".into());
        };
        let panes = match native_panes(snapshot, id) {
            Ok(panes) => panes,
            Err(reason) => return Some(reason),
        };
        if panes.is_empty() {
            return Some(
                "This profile declares no launchable panes; its actions are in the palette.".into(),
            );
        }
        if panes
            .iter()
            .filter(|(_, placement)| *placement == PluginPanePlacement::Overlay)
            .count()
            > 1
        {
            return Some(
                "Phux supports one overlay at a time; this profile requests several.".into(),
            );
        }
        None
    }

    pub(crate) fn launch_plugin_contribution(&mut self, id: &ContributionId) {
        let plugin = id.plugin.as_str();
        if self.plugins.dialogue.is_some() {
            self.say(
                NoticeKind::Info,
                "Close the active extension presentation first.",
            );
            return;
        }
        if !self.plugin_retirement_capacity() {
            return;
        }
        let Some(snapshot) = self.plugins.actions.snapshot.as_ref() else {
            return;
        };
        let panes = match native_panes(snapshot, id) {
            Ok(panes) => panes,
            Err(why) => {
                self.say(NoticeKind::Error, why);
                return;
            }
        };
        if panes.is_empty() {
            self.say(
                NoticeKind::Info,
                "This profile declares no launchable panes; its actions are in the palette.",
            );
            return;
        }
        if panes
            .iter()
            .filter(|(_, place)| *place == PluginPanePlacement::Overlay)
            .count()
            > 1
        {
            self.say(
                NoticeKind::Error,
                "Phux supports one overlay at a time; this profile requests several.",
            );
            return;
        }
        let request = phux_plugin::PluginActionRequest {
            plugin_id: plugin.to_owned(),
            action_id: String::new(),
            cwd: None,
            timeout: None,
            context: self.capture_plugin_context(phux_plugin::ActionSource::RunePalette),
        };
        let Some(scope) = self.plugin_scope(&request) else {
            self.say(
                NoticeKind::Error,
                format!(
                    "Pane launch refused: exact live target evidence is missing. Missing captured fields: {}.",
                    super::session::missing_capture(&request)
                ),
            );
            return;
        };
        let state = phux_plugin::paths::default_plugin_state_dir(plugin);
        let preparing = match super::worker(self.waker.clone(), move || {
            phux_plugin::paths::create_state_dir(&state).map_err(|e| e.to_string())
        }) {
            Ok(receiver) => receiver,
            Err(why) => {
                self.say(NoticeKind::Error, why);
                return;
            }
        };
        self.plugins.invocation += 1;
        self.plugins.dialogue = Some(Dialogue {
            serial: self.plugins.invocation,
            scope,
            starting: None,
            session: None,
            prompt: None,
            waiting: None,
            unresolved: Vec::new(),
            creations: Vec::new(),
            courier: None,
            courier_start: None,
            owned: Vec::new(),
            next_handle: 0,
            closing: None,
            preparing: Some(preparing),
            started: std::time::Instant::now(),
            failures: std::collections::VecDeque::new(),
            completed: true,
            native: Some(NativePlan {
                panes: panes.into(),
                result: None,
            }),
        });
    }

    pub(super) fn poll_native_plan(&mut self, d: &mut Dialogue) -> bool {
        let Some(native) = d.native.as_mut() else {
            return true;
        };
        if let Some(result) = native.result.take()
            && !matches!(result, EffectResult::Success { .. })
        {
            self.say(
                NoticeKind::Error,
                format!("Extension presentation: {result:?}"),
            );
            return false;
        }
        if d.waiting.is_some() || d.preparing.is_some() {
            return true;
        }
        if let Some((pane, placement)) = native.panes.pop_front() {
            return self.plugin_open(d, 0, &pane, placement);
        }
        d.owned
            .retain(|pane| !pane.overlay || self.connection.popup.owned_by(d.serial));
        !d.owned.is_empty()
    }

    pub(crate) fn close_plugin_contribution(&mut self) {
        self.retire_plugin_dialogue("Closed by user.");
    }
}

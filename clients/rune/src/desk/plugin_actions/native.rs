//! Native pane/profile palette commits use the same captured scope and handles.
use super::{Dialogue, NativePlan};
use crate::desk::{Desk, NoticeKind};
use phux_plugin::catalog::Contribution;
use phux_plugin::wire::{EffectResult, PluginPanePlacement};

type PanePlan = Vec<(String, PluginPanePlacement)>;

fn native_panes(
    snapshot: &phux_plugin::catalog::CatalogSnapshot,
    plugin: &str,
    local: &str,
    kind: &str,
) -> Result<PanePlan, String> {
    let entry = snapshot
        .entries
        .iter()
        .find(|e| {
            e.id.plugin == plugin
                && e.id.local == local
                && matches!(
                    (&e.contribution, kind),
                    (Contribution::Pane(_), "pane") | (Contribution::Profile(_), "profile")
                )
        })
        .ok_or("Contribution retired.")?;
    match &entry.contribution {
        Contribution::Pane(pane) => Ok(vec![(pane.id.clone(), pane.placement)]),
        Contribution::Profile(profile) => profile_panes(snapshot, plugin, profile),
        _ => Err("Unsupported contribution kind.".into()),
    }
}

fn profile_panes(
    snapshot: &phux_plugin::catalog::CatalogSnapshot,
    plugin: &str,
    profile: &phux_config::plugin::PluginManifestProfile,
) -> Result<PanePlan, String> {
    if !profile.agents.is_empty() || !profile.events.is_empty() {
        return Err("This profile needs agent/event activation; Rune can launch pane-only profiles. The shared activation owner handles agent/event declarations.".into());
    }
    profile
        .panes
        .iter()
        .map(|role| {
            snapshot
                .entries
                .iter()
                .find_map(|e| {
                    if e.id.plugin != plugin || e.id.local != role.pane {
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
    pub(crate) fn launch_plugin_contribution(&mut self, plugin: &str, local: &str, kind: &str) {
        if self.plugins.dialogue.is_some() {
            self.say(
                NoticeKind::Info,
                "Close the active extension presentation first.",
            );
            return;
        }
        let Some(snapshot) = self.plugins.actions.snapshot.as_ref() else {
            return;
        };
        let panes = match native_panes(snapshot, plugin, local, kind) {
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
                "Rune supports one overlay at a time; this profile requests several.",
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
                "Pane launch refused: exact live target evidence is missing.",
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
            owned: Vec::new(),
            next_handle: 0,
            closing: None,
            preparing: Some(preparing),
            started: std::time::Instant::now(),
            failures: std::collections::VecDeque::new(),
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

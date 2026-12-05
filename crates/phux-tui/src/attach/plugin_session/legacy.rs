//! One attach-owned captured legacy action; process policy stays shared.
use super::Launch;

pub(in crate::attach) struct LegacyInvocation {
    pub action: phux_plugin::LegacyAction,
    pub launch: Launch,
    pub server: Vec<u8>,
    pub completion_seen: bool,
    pub scope_retired: bool,
}
impl LegacyInvocation {
    pub(in crate::attach) fn start(
        launch: Launch,
        catalog: &phux_plugin::catalog::CatalogSnapshot,
        server: Vec<u8>,
    ) -> Result<Self, String> {
        if launch.generation != catalog.generation {
            return Err("catalog generation replaced before legacy launch".into());
        }
        let expected = phux_plugin::catalog::ContributionId::action(
            &launch.request.plugin_id,
            &launch.request.action_id,
        );
        if launch.contribution != expected {
            return Err("captured legacy contribution identity mismatch".into());
        }
        let action = phux_plugin::start_catalog_legacy_action(
            catalog,
            &launch.request,
            phux_plugin::run_log::default_path(),
        )
        .map_err(|error| error.to_string())?;
        Ok(Self {
            action,
            launch,
            server,
            completion_seen: false,
            scope_retired: false,
        })
    }

    pub(in crate::attach) fn cancel(&mut self) {
        self.scope_retired = true;
        self.action.cancel();
    }

    pub(in crate::attach) fn presentation_exists(
        &self,
        workspace: &crate::layout::ArrangementDoc,
        panes: &std::collections::HashMap<
            phux_protocol::ResourceId,
            crate::attach::pane_state::PaneSlot,
        >,
    ) -> bool {
        let Some(anchor) = self.launch.anchor.as_ref() else {
            return true;
        };
        let Some(group) = self.launch.anchor_group else {
            return crate::attach::floating::floating_pane(panes) == Some(anchor);
        };
        workspace
            .groups
            .iter()
            .find(|candidate| candidate.id == group)
            .and_then(|candidate| candidate.state.tree.as_ref())
            .is_some_and(|tree| crate::layout::leaves(tree).contains(anchor))
    }

    pub(in crate::attach) async fn shutdown(&mut self) {
        self.cancel();
        if !self.completion_seen
            && tokio::time::timeout(std::time::Duration::from_secs(2), self.action.finish())
                .await
                .is_err()
        {
            // The shared worker still owns/reaps its process group; dropping
            // this handle also cancels. No frontend PID signaling or retry.
            tracing::warn!(plugin = %self.launch.contribution.plugin, "legacy cleanup deadline exceeded");
        }
    }
}

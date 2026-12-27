//! Map terminal slots to window-local native views only after geometry is resolved.
use crate::desk::Desk;
use phux_client_core::layout::leaves;
use phux_protocol::ids::ResourceId;

impl Desk {
    /// Layout ownership never grants a terminal view or keyboard authority.
    pub(crate) fn companion<'a>(&'a self, id: &ResourceId) -> Option<(&'a ResourceId, &'a str)> {
        let topology = self.connection.topology.as_ref()?;
        let agent = topology.agent_sessions.iter().find(|a| &a.id == id)?;
        let parent = agent.parent.as_ref()?;
        if !self.same_workspace(parent, id) {
            return None;
        }
        crate::features::draws(self, id)?;
        Some((parent, agent.native_id.as_deref()?))
    }

    pub(crate) fn same_workspace(&self, parent: &ResourceId, child: &ResourceId) -> bool {
        let Some(topology) = self.connection.topology.as_ref() else {
            return false;
        };
        parent.host() == child.host()
            && topology.pane(parent).is_some_and(|pane| {
                crate::desk::view_intent::resource_session(topology, child) == Some(pane.session_id)
            })
    }

    pub(in crate::desk) fn shown_layout_owner(&self) -> Option<&ResourceId> {
        self.shown_resource()
    }

    pub(in crate::desk) fn tab_presentation<'a>(
        &'a self,
        parent: &'a ResourceId,
    ) -> &'a ResourceId {
        let Some((view, native)) = self.connection.tabs.presentations.get(parent) else {
            return parent;
        };
        if self.companion(view) == Some((parent, native.as_str())) {
            view
        } else {
            parent
        }
    }

    pub(in crate::desk) fn retained_views(&self) -> Vec<ResourceId> {
        let mut wanted: Vec<ResourceId> = self.navigation_tree().map_or_default(leaves);
        for (parent, (view, _)) in &self.connection.tabs.presentations {
            if wanted.contains(view) {
                wanted.push(parent.clone());
            }
        }
        // A slot's hidden tabs keep views: attached, sized, ready to show.
        let hidden: Vec<ResourceId> = (self.connection.slots.iter())
            .filter(|slot| wanted.contains(slot.showing()))
            .flat_map(|slot| {
                slot.strip
                    .iter()
                    .filter(|tab| *tab != slot.showing())
                    .cloned()
            })
            .collect();
        wanted.extend(hidden);
        wanted
    }
}

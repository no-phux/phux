//! Map terminal slots to window-local native views only after geometry is resolved.
use crate::desk::Desk;
use phux_client_core::layout::{LayoutNode, leaves};
use phux_protocol::ids::ResourceId;

impl Desk {
    /// The tab whose panes the stage draws: a split's new pane or a closed
    /// one leaves it the same tab.
    pub(in crate::desk) fn drawn_tab(&self) -> Option<[u8; 16]> {
        let drawn = leaves(self.connection.layout.as_ref()?);
        let list = &self.connection.tabs.list;
        let tab = list.iter().find(|t| {
            drawn
                .iter()
                .any(|id| t.resources.contains(self.layout_owner(id)))
        });
        tab.map(|t| t.id)
    }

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

    pub(crate) fn layout_owner<'a>(&'a self, id: &'a ResourceId) -> &'a ResourceId {
        if self.phone.is_some() {
            return id;
        }
        self.companion(id).map_or(id, |(parent, _)| parent)
    }

    pub(in crate::desk) fn shown_layout_owner(&self) -> Option<&ResourceId> {
        self.shown_resource().map(|id| self.layout_owner(id))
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

    pub(super) fn project_views(&mut self, tree: &mut LayoutNode) {
        if self.phone.is_some() {
            self.connection.tabs.presentations.clear();
            return;
        }
        let mut choices = std::mem::take(&mut self.connection.tabs.presentations);
        choices
            .retain(|parent, (id, native)| self.companion(id) == Some((parent, native.as_str())));
        if let Some(id) = self.shown_resource() {
            if let Some((parent, native)) = self.companion(id) {
                choices.insert(parent.clone(), (id.clone(), native.to_owned()));
            } else {
                choices.remove(id);
            }
        }
        if !choices.is_empty() {
            let placed = leaves(tree);
            choices.retain(|_, (view, _)| !placed.contains(view));
        }
        self.connection.tabs.presentations = choices;
        if !self.connection.tabs.presentations.is_empty() {
            self.project_leaves(tree);
        }
    }

    fn project_leaves(&self, tree: &mut LayoutNode) {
        match tree {
            LayoutNode::Leaf(id) => {
                if let Some((view, _)) = self.connection.tabs.presentations.get(id) {
                    id.clone_from(view);
                }
            }
            LayoutNode::Split { left, right, .. } => {
                self.project_leaves(left);
                self.project_leaves(right);
            }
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

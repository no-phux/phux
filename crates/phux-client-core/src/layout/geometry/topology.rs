//! Normalized canonical topology continuity, independent of frontend polling.

use std::collections::HashMap;

use phux_protocol::wire::frame::{ArrangementDoc, ArrangementNode, EntryTarget, SplitDirection};

use super::{SplitDir, TopologyPart};

/// Opaque continuity evidence scoped to a single runtime producer, not an
/// ownership/connection fence. Never persist or send it to a peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopologyToken(u64);

/// Current per-group topology evidence. No history or canonical ratios.
/// Missing tokens cannot prove continuity (including allocator exhaustion).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TopologySnapshot {
    groups: HashMap<[u8; 16], GroupTopology>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GroupTopology {
    topology: Vec<TopologyPart<([u8; 16], EntryTarget)>>,
    token: TopologyToken,
}

impl TopologySnapshot {
    /// This group's continuity token, or no valid continuity evidence.
    #[must_use]
    pub fn group_token(&self, group: [u8; 16]) -> Option<TopologyToken> {
        self.groups.get(&group).map(|group| group.token)
    }
}

/// Checked monotonic token allocation.
///
/// Retain this clock while retiring snapshots so removed/reinserted groups or arrangements never reuse tokens.
/// Storage is constant; snapshots contain only currently observed groups.
/// Exhaustion permanently fails closed instead of wrapping into an old token.
#[derive(Debug, Clone)]
pub struct TopologyClock {
    next: Option<u64>,
}

impl Default for TopologyClock {
    fn default() -> Self {
        Self { next: Some(0) }
    }
}

impl TopologyClock {
    /// Observe EVERY canonical arrangement fold, before handle pruning.
    ///
    /// Reuse only the immediately preceding snapshot of this exact arrangement.
    /// Changed/new groups get fresh tokens; all other groups retain theirs.
    /// Ratios, metadata, group order and slot default/strip order are ignored.
    /// Entry identities and targets, split axes/shape and slot membership count.
    #[must_use]
    pub fn observe(
        &mut self,
        previous: Option<&TopologySnapshot>,
        canonical: &ArrangementDoc,
    ) -> TopologySnapshot {
        if self.next.is_none() {
            return TopologySnapshot::default();
        }
        let mut groups = HashMap::new();
        for group in &canonical.groups {
            let mut topology = Vec::new();
            collect_topology(&group.tree, &mut topology);
            let prior = previous
                .and_then(|snapshot| snapshot.groups.get(&group.id))
                .filter(|prior| prior.topology == topology);
            let token = if let Some(prior) = prior {
                prior.token
            } else if let Some(token) = self.allocate() {
                token
            } else {
                return TopologySnapshot::default();
            };
            groups.insert(group.id, GroupTopology { topology, token });
        }
        TopologySnapshot { groups }
    }

    fn allocate(&mut self) -> Option<TopologyToken> {
        let next = self.next?;
        self.next = next.checked_add(1);
        Some(TopologyToken(next))
    }
}

fn collect_topology(tree: &ArrangementNode, out: &mut Vec<TopologyPart<([u8; 16], EntryTarget)>>) {
    match tree {
        ArrangementNode::Leaf(entry) => {
            let members = std::iter::once(entry)
                .chain(&entry.tabs)
                .map(|tab| (tab.entry, tab.target.clone()))
                .collect();
            out.push(TopologyPart::Leaf(members));
        }
        ArrangementNode::Split {
            dir, first, second, ..
        } => {
            let axis = match dir {
                SplitDirection::Horizontal => SplitDir::Horizontal,
                SplitDirection::Vertical => SplitDir::Vertical,
            };
            out.push(TopologyPart::Split(axis));
            collect_topology(first, out);
            collect_topology(second, out);
        }
    }
}

#[cfg(test)]
mod tests;

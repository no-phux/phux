//! What the last arrangement read said of the session's groups and members.

use phux_protocol::ResourceId;
use phux_protocol::ids::ResourceKey;
use phux_protocol::wire::frame::{
    ArrangementGroup, ArrangementOwner, ArrangementValue, EntryTarget, ResourceRecord,
};

/// Durable evidence from the last arrangement read.
#[derive(Debug)]
pub(in crate::attach) struct ActionPlacement {
    pub(super) server: Option<Vec<u8>>,
    pub(super) authority: phux_protocol::ids::AuthorityId,
    pub(super) stored: ArrangementValue,
    pub(super) members: Vec<ResourceRecord>,
}

impl ActionPlacement {
    /// Whether the read left `resource` out for want of a live handle.
    pub(super) fn lacks_live(&self, resource: &ResourceKey) -> bool {
        self.members
            .iter()
            .any(|member| member.key == *resource && member.live.is_none())
    }

    /// User titles for live members of the arrangement's session.
    pub(in crate::attach) fn pane_titles(
        &self,
    ) -> impl Iterator<Item = (&phux_protocol::ResourceId, &Option<String>)> {
        self.members
            .iter()
            .filter_map(|pane| Some((pane.live.as_ref()?, &pane.name)))
    }

    /// Cached presentation identity, never a grant of execution authority.
    pub(in crate::attach) fn matches_arrangement(
        &self,
        target: &phux_plugin::ActionTarget,
    ) -> bool {
        target.authority.as_deref() == Some(self.authority.to_string().as_str())
            && target.arrangement.as_deref() == Some(self.stored.key.to_string().as_str())
    }

    pub(in crate::attach) fn capture(
        &self,
        target: &mut phux_plugin::ActionTarget,
        group: Option<[u8; 16]>,
        focused: Option<&ResourceId>,
    ) {
        target.authority = Some(self.authority.to_string());
        target.arrangement = Some(self.stored.key.to_string());
        match self.stored.owner {
            ArrangementOwner::Session(session) => target.session = Some(session.to_string()),
            ArrangementOwner::Workspace(workspace) => {
                target.workspace = Some(workspace.to_string());
            }
            _ => {}
        }
        let group = self
            .stored
            .document
            .groups
            .iter()
            .find(|row| Some(row.id) == group);
        target.group = group.map(|group| hex_id(&group.id));
        let Some(focused) = focused else { return };
        let record = self
            .members
            .iter()
            .find(|member| member.live.as_ref() == Some(focused));
        target.resource = record.map(|record| record.key.to_string());
        let activation = record.and_then(|record| record.activation);
        target.activation = activation.map(|activation| activation.id.get());
        target.instance = activation.map(|activation| hex_id(activation.instance.as_bytes()));
        target.entry = group.and_then(|group| exact_entry(group, record, focused));
        if target.entry.is_none() {
            // Floating or not-yet-placed focus has no observed entry in this
            // group, even though the layout underneath has an active group.
            target.group = None;
        }
    }
}

fn exact_entry(
    group: &ArrangementGroup,
    record: Option<&ResourceRecord>,
    focused: &ResourceId,
) -> Option<String> {
    let target = match focused {
        ResourceId::Local { .. } => EntryTarget::Member(record?.key),
        ResourceId::Satellite { host, id } => EntryTarget::Satellite {
            host: host.clone(),
            id: *id,
        },
    };
    phux_client_core::layout::wire::unique_entry_for_target(group, &target)
        .map(|entry| hex_id(&entry))
}

fn hex_id(id: &[u8; 16]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(32);
    for byte in id {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests {
    use phux_protocol::wire::frame::{ArrangementNode, EntryRef};

    use super::*;

    #[test]
    fn entry_identity_is_missing_for_duplicate_presentations_in_one_group() {
        let resource = ResourceId::satellite("worker", 7);
        let target = EntryTarget::Satellite {
            host: "worker".into(),
            id: 7,
        };
        let mut entry = EntryRef::new([1; 16], target.clone());
        let group = |entry| ArrangementGroup::new([3; 16], None, ArrangementNode::Leaf(entry));
        assert_eq!(
            exact_entry(&group(entry.clone()), None, &resource),
            Some("01".repeat(16))
        );
        entry.tabs.push(EntryRef::new([2; 16], target));
        assert_eq!(exact_entry(&group(entry), None, &resource), None);
    }
}

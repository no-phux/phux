//! A split's divider moved for this window alone. It never publishes an
//! arrangement write.

use phux_client_core::layout::{ArrangementDoc, LayoutNode};
use phux_client_runtime::Client;

use super::{MIN_RATIO, SplitPath, with_ratio};
use crate::desk::Desk;

impl Desk {
    /// Give the split at `path` a ratio of this window's own.
    pub fn set_divider(&mut self, path: &[bool], ratio: f32) {
        if !ratio.is_finite() {
            return;
        }
        let ratio = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let Some(doc) = self.divider_arrangement(&client) else {
            return;
        };
        let Some(group) = doc.groups.get(doc.active) else {
            return;
        };
        let Some(tree) = group.state.tree.as_ref() else {
            return;
        };
        if let Some(tree) = with_ratio(tree, path, ratio) {
            match self.record_client_geometry(&client, group.id, &tree) {
                Ok(_) => return,
                Err(error) => self.divider_not_saved(&error),
            }
        }
        self.refresh_layout(&client);
        self.fit();
    }

    /// Move the focused pane's nearest divider across (`horizontal`) or
    /// down the window by `step` of its split, as an arrow on the
    /// focused divider does. Nothing when no such divider holds the pane.
    pub(crate) fn nudge_divider(&mut self, horizontal: bool, step: f32) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let Some(focused) = self.shown_resource().cloned() else {
            return;
        };
        let Some(doc) = self.divider_arrangement(&client) else {
            return;
        };
        let tree = doc
            .groups
            .get(doc.active)
            .and_then(|g| g.state.tree.as_ref());
        let Some((path, ratio)) = tree.and_then(|tree| nearest_split(tree, &focused, horizontal))
        else {
            return;
        };
        self.set_divider(&path, ratio + step);
    }

    fn divider_arrangement(&mut self, client: &Client) -> Option<ArrangementDoc> {
        let arrangement = self.effective_arrangement(client);
        if !self.connection.divider.owned() {
            self.refresh_layout(client);
            self.fit();
            return None;
        }
        arrangement.map(|(_, doc)| doc)
    }

    #[expect(
        clippy::print_stderr,
        reason = "stderr is the app's log for a failure the window also reports"
    )]
    fn divider_not_saved(&mut self, error: &str) {
        eprintln!("Divider not saved: {error}");
        self.say(
            super::super::NoticeKind::Error,
            "Divider not saved. Try again.",
        );
    }
}

/// The deepest split over `leaf` that lies across (`horizontal`: side by
/// side) or stacks, with its path and ratio.
fn nearest_split(
    tree: &LayoutNode,
    leaf: &phux_protocol::ids::ResourceId,
    horizontal: bool,
) -> Option<(SplitPath, f32)> {
    let mut at = tree;
    let mut path = SplitPath::new();
    let mut found = None;
    while let LayoutNode::Split {
        dir,
        ratio,
        left,
        right,
    } = at
    {
        if (*dir == phux_client_core::layout::SplitDir::Horizontal) == horizontal {
            found = Some((path.clone(), *ratio));
        }
        let right_side = !super::leaves(left).contains(leaf);
        path.push(right_side);
        at = if right_side { right } else { left };
    }
    (at == &LayoutNode::Leaf(leaf.clone()))
        .then_some(found)
        .flatten()
}

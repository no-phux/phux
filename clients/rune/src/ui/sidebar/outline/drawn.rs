//! Where a session's group folds.

use phux_client_runtime::outline::{Group, Level, Node};

use super::model::{Model, Source};
use crate::desk::Desk;

/// Local session `id`'s group in the view drawn now: its fold path and
/// whether it is folded. `None` where the view does not nest by session.
pub(crate) fn session_fold(desk: &Desk, id: u32) -> Option<(String, bool)> {
    let all = desk.addressable();
    let model = Model::new(desk, &all);
    let index = (model.sources.iter()).position(|s| matches!(s, Source::Local(d) if d.id == id))?;
    let nodes = model.outline(desk);
    let group = session_group(&nodes, index)?;
    Some((group.path.clone(), group.folded))
}

fn session_group(nodes: &[Node], session: usize) -> Option<&Group> {
    nodes.iter().find_map(|node| match node {
        Node::Group(group) if group.level == Level::Session && group.session == Some(session) => {
            Some(group)
        }
        Node::Group(group) => session_group(&group.children, session),
        _ => None,
    })
}

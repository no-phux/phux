//! What the sidebar draws now: which local session headers and which rows
//! a fold or a view's filter left on screen. Drops and "focus the sidebar"
//! act only on these, never on a rectangle a hidden row left behind.

use std::collections::HashSet;

use phux_client_runtime::outline::{Group, Level, Node};
use phux_protocol::ids::{ResourceId, SessionKey};

use super::model::{Model, Source, Unit};
use crate::desk::Desk;

/// The local session headers and rows on screen.
#[derive(Debug, Default)]
pub(crate) struct Drawn {
    /// Sessions whose header (or merged row) is drawn, with their ids.
    pub(crate) sessions: HashSet<(SessionKey, u32)>,
    /// Rows drawn, by their lead resource, which names and keys each.
    pub(crate) rows: HashSet<ResourceId>,
    /// The same rows, top to bottom.
    pub(crate) order: Vec<ResourceId>,
}

impl Drawn {
    /// Whether session `id`'s header is drawn.
    pub(crate) fn session(&self, id: u32) -> bool {
        self.sessions.iter().any(|(_, s)| *s == id)
    }
}

/// What `desk`'s sidebar draws, as its view nests it now.
pub(crate) fn drawn(desk: &Desk) -> Drawn {
    let all = desk.addressable();
    let model = Model::new(desk, &all);
    let mut out = Drawn::default();
    walk(&model, desk, &model.outline(desk), &mut out);
    out
}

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

fn walk(model: &Model<'_>, desk: &Desk, nodes: &[Node], out: &mut Drawn) {
    for node in nodes {
        match node {
            Node::Leaf(leaf) => row(model, desk, *leaf, out),
            Node::Session(session) => header(model, *session, out),
            Node::Group(group) => {
                if group.level == Level::Session
                    && let Some(session) = group.session
                {
                    header(model, session, out);
                }
                // A merged row draws on its session's line, unless it is a
                // split, which draws under a header and folds with it.
                if let Some(leaf) = group.merged
                    && !(group.folded && split(model, leaf))
                {
                    row(model, desk, leaf, out);
                }
                walk(model, desk, &group.children, out);
            }
        }
    }
}

fn header(model: &Model<'_>, session: usize, out: &mut Drawn) {
    if let Source::Local(descriptor) = &model.sources[session]
        && let Some(key) = descriptor.key
    {
        out.sessions.insert((key, descriptor.id));
    }
}

fn split(model: &Model<'_>, leaf: usize) -> bool {
    matches!(&model.units[leaf], Unit::Local(item) if item.members().len() > 1)
}

fn row(model: &Model<'_>, desk: &Desk, leaf: usize, out: &mut Drawn) {
    if let Unit::Local(item) = &model.units[leaf] {
        let id = item.lead(&desk.activities).id.clone();
        if out.rows.insert(id.clone()) {
            out.order.push(id);
        }
    }
}

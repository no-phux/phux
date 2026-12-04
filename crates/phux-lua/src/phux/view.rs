//! Rex's session reads (`session.list`, `session.view`,
//! `session.list_blocks`) built from a phux state snapshot and a session's
//! arrangement, without I/O.

use phux_client::layout::{ArrangementDoc, Group, LayoutNode, SplitDir};
use phux_protocol::ids::{ResourceId, hex16};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};
use serde_json::{Map, Value, json};

use super::ids;

/// The creator every phux Terminal reports as.
pub(super) const CREATOR: &str = "com.superlogical.terminal";
/// The flavor every phux Terminal reports as.
pub(super) const FLAVOR: &str = "com.superlogical.terminal.shell";
/// The label of a block nobody named, as Rex labels a shell.
const DEFAULT_LABEL: &str = "shell";

/// A session's arrangement and the revision it was read at.
#[derive(Debug, Clone, Default)]
pub(super) struct Arranged {
    /// The groups (Rex windows) and the stored active index.
    pub(super) doc: ArrangementDoc,
    /// The arrangement record's revision.
    pub(super) revision: u64,
}

/// `session.list`.
pub(super) fn session_list(snapshot: &SessionSnapshot) -> Value {
    let sessions: Vec<Value> = snapshot
        .sessions
        .iter()
        .map(|session| json!({"session_id": ids::session_id(session), "label": session.name}))
        .collect();
    json!({ "sessions": sessions })
}

/// The Terminals of `session`, in snapshot order.
pub(super) fn session_blocks<'a>(
    snapshot: &'a SessionSnapshot,
    session: &SessionInfo,
) -> impl Iterator<Item = &'a ResourceInfo> + 'a {
    let id = session.id;
    snapshot.resources.iter().filter(move |info| {
        info.kind.is_terminal() && phux_client::resource::session_of(snapshot, &info.id) == Some(id)
    })
}

/// A block's label: its user label, else Rex's default.
pub(super) fn block_label(info: &ResourceInfo) -> &str {
    info.title
        .as_deref()
        .filter(|title| !title.is_empty())
        .unwrap_or(DEFAULT_LABEL)
}

/// The fields every block listing shares.
pub(super) fn block_entry(info: &ResourceInfo) -> Map<String, Value> {
    let mut entry = Map::new();
    entry.insert("block_id".into(), ids::block_id(&info.id).into());
    entry.insert("label".into(), block_label(info).into());
    entry.insert("creator_name".into(), CREATOR.into());
    entry.insert("flavor".into(), FLAVOR.into());
    entry
}

/// A window's label: the group's name, else one made from its id.
pub(super) fn window_label(group: &Group) -> String {
    if group.name.is_empty() {
        format!("Window {}", &hex16(&group.id)[24..])
    } else {
        group.name.clone()
    }
}

/// The group whose tree holds `id`.
pub(super) fn group_of<'a>(doc: &'a ArrangementDoc, id: &ResourceId) -> Option<&'a Group> {
    doc.groups.iter().find(|group| {
        group
            .state
            .tree
            .as_ref()
            .is_some_and(|tree| tree.leaves().contains(&id))
    })
}

/// A `session.list_blocks` entry, or `session.describe_block`'s `block`.
pub(super) fn listed_block(info: &ResourceInfo, token: &str, doc: &ArrangementDoc) -> Value {
    let mut entry = block_entry(info);
    match group_of(doc, &info.id) {
        Some(group) => {
            entry.insert("placement".into(), "placed".into());
            entry.insert("window_id".into(), ids::window_id(token, &group.id).into());
        }
        None => {
            entry.insert("placement".into(), "detached".into());
        }
    }
    Value::Object(entry)
}

/// `session.list_blocks`.
pub(super) fn list_blocks(
    snapshot: &SessionSnapshot,
    session: &SessionInfo,
    doc: &ArrangementDoc,
) -> Value {
    let token = ids::session_token(session);
    let blocks: Vec<Value> = session_blocks(snapshot, session)
        .map(|info| listed_block(info, &token, doc))
        .collect();
    json!({ "blocks": blocks })
}

/// `session.view`.
pub(super) fn session_view(
    snapshot: &SessionSnapshot,
    session: &SessionInfo,
    arranged: &Arranged,
) -> Value {
    let token = ids::session_token(session);
    let doc = &arranged.doc;
    let windows: Vec<Value> = doc
        .groups
        .iter()
        .map(|group| window_json(snapshot, &token, group))
        .collect();
    let mut view = Map::new();
    view.insert("revision".into(), arranged.revision.into());
    view.insert("session_id".into(), ids::session_id(session).into());
    view.insert("label".into(), session.name.clone().into());
    if let Some(active) = doc.groups.get(doc.active) {
        view.insert(
            "active_window_id".into(),
            ids::window_id(&token, &active.id).into(),
        );
    }
    view.insert("windows".into(), windows.into());
    Value::Object(view)
}

/// One Rex window: a phux group with its single tiled layer.
fn window_json(snapshot: &SessionSnapshot, token: &str, group: &Group) -> Value {
    let tree = group.state.tree.as_ref();
    let leaves: Vec<&ResourceId> = tree.map(LayoutNode::leaves).unwrap_or_default();
    let blocks: Vec<Value> = leaves.iter().map(|id| leaf_block(snapshot, id)).collect();
    let layout = tree.map_or(Value::Null, |tree| {
        layout_json(
            tree,
            [0.0, 0.0, 1.0, 1.0],
            &SplitNamer {
                token,
                group: &group.id,
            },
            "",
        )
    });
    let mut window = Map::new();
    window.insert("window_id".into(), ids::window_id(token, &group.id).into());
    window.insert("label".into(), window_label(group).into());
    if let Some(focus) = focused(group, &leaves) {
        window.insert("focused_block_id".into(), ids::block_id(focus).into());
    }
    window.insert(
        "layers".into(),
        json!([{
            "layer_id": ids::layer_id(token, &group.id),
            "kind": "tiled",
            "bounds": [0, 0, 1, 1],
            "layout": layout,
            "blocks": blocks,
        }]),
    );
    Value::Object(window)
}

/// The group's stored focus when it is one of its leaves, else its first.
fn focused<'a>(group: &'a Group, leaves: &[&'a ResourceId]) -> Option<&'a ResourceId> {
    group
        .state
        .focus
        .as_ref()
        .filter(|focus| leaves.contains(focus))
        .or_else(|| leaves.first().copied())
}

/// A layer's block entry; a leaf the snapshot lacks keeps only its id.
fn leaf_block(snapshot: &SessionSnapshot, id: &ResourceId) -> Value {
    snapshot
        .resources
        .iter()
        .find(|info| info.id == *id)
        .map_or_else(
            || json!({ "block_id": ids::block_id(id) }),
            |info| Value::Object(block_entry(info)),
        )
}

/// Names splits by their path from the window's root.
struct SplitNamer<'a> {
    token: &'a str,
    group: &'a [u8; 16],
}

/// Rex's direction word for a phux split axis.
pub(super) const fn direction_word(dir: SplitDir) -> &'static str {
    match dir {
        SplitDir::Horizontal => "horizontal",
        SplitDir::Vertical => "vertical",
    }
}

/// One layout node and its rect, `[x, y, w, h]` fractions of the window.
fn layout_json(node: &LayoutNode, rect: [f64; 4], names: &SplitNamer<'_>, path: &str) -> Value {
    match node {
        LayoutNode::Leaf(id) => json!({ "block_id": ids::block_id(id), "rect": rect }),
        LayoutNode::Split {
            dir,
            ratio,
            left,
            right,
        } => {
            let ratio = f64::from(*ratio);
            let (before, after) = split_rect(rect, *dir, ratio);
            json!({
                "rect": rect,
                "split": {
                    "split_id": ids::split_id(names.token, names.group, path),
                    "direction": direction_word(*dir),
                    "ratio": ratio,
                    "before": layout_json(left, before, names, &format!("{path}0")),
                    "after": layout_json(right, after, names, &format!("{path}1")),
                },
            })
        }
    }
}

/// Divides `rect` between a split's two sides.
fn split_rect(rect: [f64; 4], dir: SplitDir, ratio: f64) -> ([f64; 4], [f64; 4]) {
    let [x, y, w, h] = rect;
    match dir {
        SplitDir::Horizontal => {
            let first = w * ratio;
            ([x, y, first, h], [x + first, y, w - first, h])
        }
        SplitDir::Vertical => {
            let first = h * ratio;
            ([x, y, w, first], [x, y + first, w, h - first])
        }
    }
}

#[cfg(test)]
mod tests;

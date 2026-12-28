//! A session as `session.view` and the listings have it, without I/O.

use phux_client_core::blocks::SessionView;
use phux_core::block::{Axis, Block, BlockKey, LayoutNode, Share, Stack, Tab, TabKey};
use serde_json::{Map, Value, json};

use super::ids;
use crate::rex::terminal;

/// A session with everything in it, and what was looked at last.
#[derive(Debug, Clone, Copy)]
pub(super) struct Whole<'a> {
    pub(super) view: &'a SessionView,
    shown: Option<BlockKey>,
}

/// The innermost split with one block on each side of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Between {
    pub(super) axis: Axis,
    /// Its way from the root: `0` for a first side, `1` for a second.
    pub(super) path: String,
    /// Whether the first of the two is on the first side.
    pub(super) in_order: bool,
}

impl<'a> Whole<'a> {
    pub(super) const fn new(view: &'a SessionView, shown: Option<BlockKey>) -> Self {
        Self { view, shown }
    }

    /// The tab that was shown last, else the first.
    pub(super) fn shown_tab(&self) -> Option<TabKey> {
        let shown = self.shown.and_then(|block| self.view.tab_of(block));
        shown.or_else(|| self.view.tabs().next().map(|tab| tab.key))
    }

    /// The block with the keyboard in a tab, else the first in front.
    pub(super) fn focused(&self, tab: &Tab) -> Option<BlockKey> {
        let shown = self.shown.filter(|block| tab.layout.holds(*block));
        let first = || Some(tab.layout.leaves().first()?.default_front());
        shown.or_else(first)
    }

    /// Its number. None for one that this caller may not see.
    pub(super) fn id(&self, block: BlockKey) -> Option<String> {
        Some(ids::block(self.view.block(block)?.alias))
    }

    fn window_id(&self, tab: TabKey) -> String {
        ids::window(self.view.session().key, tab)
    }

    /// `session.view`.
    pub(super) fn json(&self) -> Value {
        let session = self.view.session();
        let windows: Vec<_> = self.view.tabs().map(|tab| self.window(tab)).collect();
        let mut view = Map::new();
        view.insert("revision".into(), self.view.view().into());
        view.insert("session_id".into(), ids::session(session.key).into());
        view.insert("label".into(), session.name.clone().into());
        if let Some(tab) = self.shown_tab() {
            view.insert("active_window_id".into(), self.window_id(tab).into());
        }
        view.insert("windows".into(), windows.into());
        Value::Object(view)
    }

    /// `session.list_blocks`.
    pub(super) fn blocks(&self) -> Value {
        let blocks: Vec<_> = self.view.blocks().map(|block| self.listed(block)).collect();
        json!({ "blocks": blocks })
    }

    /// One of them, or the `block` of `session.describe_block`.
    pub(super) fn listed(&self, block: &Block) -> Value {
        let mut entry = entry(block);
        let tab = self.view.tab_of(block.key);
        let placement = if tab.is_some() { "placed" } else { "detached" };
        entry.insert("placement".into(), placement.into());
        if let Some(tab) = tab {
            entry.insert("window_id".into(), self.window_id(tab).into());
        }
        Value::Object(entry)
    }

    /// A tab with its one layer.
    fn window(&self, tab: &Tab) -> Value {
        let fronts = tab.layout.leaves().into_iter().map(Stack::default_front);
        let blocks: Vec<_> = fronts
            .filter_map(|front| self.view.block(front))
            .map(|block| Value::Object(entry(block)))
            .collect();
        json!({
            "window_id": self.window_id(tab.key),
            "label": label(tab),
            "focused_block_id": self.focused(tab).and_then(|block| self.id(block)),
            "layers": [{
                "layer_id": ids::layer(tab.session, tab.key),
                "kind": "tiled",
                "bounds": [0, 0, 1, 1],
                "layout": self.layout(tab, &tab.layout, [0.0, 0.0, 1.0, 1.0], ""),
                "blocks": blocks,
            }],
        })
    }

    /// One node and its rect, `[x, y, w, h]` as parts of the window.
    fn layout(&self, tab: &Tab, node: &LayoutNode<Stack>, rect: [f64; 4], path: &str) -> Value {
        let split = match node {
            LayoutNode::Leaf(stack) => {
                return json!({ "block_id": self.id(stack.default_front()), "rect": rect });
            }
            LayoutNode::Split(split) => split,
        };
        let ratio = f64::from(split.share.get()) / f64::from(Share::WHOLE);
        let (before, after) = split_rect(rect, split.axis, ratio);
        json!({
            "rect": rect,
            "split": {
                "split_id": ids::split(tab.session, tab.key, path),
                "direction": direction(split.axis),
                "ratio": ratio,
                "before": self.layout(tab, &split.first, before, &format!("{path}0")),
                "after": self.layout(tab, &split.second, after, &format!("{path}1")),
            },
        })
    }

    /// The border between two blocks of one tab, and its id.
    pub(super) fn between(&self, a: BlockKey, b: BlockKey) -> Option<(String, Between)> {
        let tab = self.view.tab(self.view.tab_of(a)?)?;
        let found = Between::find(&tab.layout, a, b)?;
        Some((ids::split(tab.session, tab.key, &found.path), found))
    }
}

impl Between {
    fn find(node: &LayoutNode<Stack>, a: BlockKey, b: BlockKey) -> Option<Self> {
        let LayoutNode::Split(split) = node else {
            return None;
        };
        for (step, side) in [('0', &split.first), ('1', &split.second)] {
            if let Some(mut found) = Self::find(side, a, b) {
                found.path.insert(0, step);
                return Some(found);
            }
        }
        let in_order = split.first.holds(a) && split.second.holds(b);
        let is_between = in_order || (split.first.holds(b) && split.second.holds(a));
        is_between.then(|| Self {
            axis: split.axis,
            path: String::new(),
            in_order,
        })
    }
}

/// What every listing says of a block.
fn entry(block: &Block) -> Map<String, Value> {
    let (creator, flavor) = (
        block.made_by.creator.as_str(),
        block.made_by.flavor.as_str(),
    );
    // Scripts written for Rex look for the names that it has for a terminal.
    let (in_rex, flavor_in_rex) = if is_terminal(block) {
        (terminal::CREATOR, terminal::FLAVOR)
    } else {
        (creator, flavor)
    };
    let mut entry = Map::new();
    entry.insert("block_id".into(), ids::block(block.alias).into());
    entry.insert("label".into(), called(block).into());
    entry.insert("creator_name".into(), in_rex.into());
    entry.insert("flavor".into(), flavor_in_rex.into());
    entry.insert("kind".into(), format!("{creator}/{flavor}").into());
    entry
}

pub(super) fn is_terminal(block: &Block) -> bool {
    block.made_by.creator.as_str() == phux_protocol::v2::terminal::CREATOR
}

/// Its name, else what it was made as.
pub(super) fn called(block: &Block) -> &str {
    let unnamed = || block.made_by.flavor.as_str();
    block.name.as_deref().unwrap_or_else(unnamed)
}

/// A tab's name, else one made of its key.
pub(super) fn label(tab: &Tab) -> String {
    tab.name
        .clone()
        .unwrap_or_else(|| unnamed(&tab.key.to_string()))
}

/// What a tab without a name is called.
pub(super) fn unnamed(key: &str) -> String {
    format!("Window {}", key.get(..8).unwrap_or(key))
}

/// Rex's word for how a split divides.
const fn direction(axis: Axis) -> &'static str {
    match axis {
        Axis::Row => "horizontal",
        Axis::Column => "vertical",
    }
}

/// Divides `rect` between a split's two sides.
fn split_rect(rect: [f64; 4], axis: Axis, ratio: f64) -> ([f64; 4], [f64; 4]) {
    let [x, y, w, h] = rect;
    match axis {
        Axis::Row => {
            let first = w * ratio;
            ([x, y, first, h], [x + first, y, w - first, h])
        }
        Axis::Column => {
            let first = h * ratio;
            ([x, y, w, first], [x, y + first, w, h - first])
        }
    }
}

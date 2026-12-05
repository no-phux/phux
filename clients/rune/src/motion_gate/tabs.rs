//! The tab row: tabs arriving and closing as the session's arrangement
//! changes on the server, the row itself appearing with a second tab and
//! going with it, and a person moving tab to tab (the pill slides, the
//! stage changes).

use phux_client_core::layout::LayoutNode;
use phux_protocol::ids::ResourceId;
use rune::motion_gate::{AllowRow, Job, Recording};

use super::{Stage, cell, tabs_of};
use crate::keys::Shortcut;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("tabs/arrives", arrives),
        cell("tabs/closes", closes),
        cell("tabs/row-appears", row_appears),
        cell("tabs/switch", switch),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    Vec::new()
}

/// Terminal `n` alone.
fn leaf(n: u32) -> LayoutNode {
    LayoutNode::Leaf(ResourceId::local(n))
}

/// Terminals `1..=count`, a tab each.
fn leaves(count: u32) -> Vec<LayoutNode> {
    (1..=count).map(leaf).collect()
}

/// A pane opens in a new window: the session gains a third tab.
fn arrives() -> Recording {
    let mut s = Stage::arranged(&tabs_of(&leaves(2), 0));
    s.arrange(&tabs_of(&leaves(3), 0), 1.0);
    s.done()
}

/// The middle tab of three closes; the last slides into its place.
fn closes() -> Recording {
    let mut s = Stage::arranged(&tabs_of(&leaves(3), 0));
    s.arrange(&tabs_of(&[leaf(1), leaf(3)], 0), 1.0);
    s.done()
}

/// One tab, then a second arrives and the row shows, then it closes and
/// the row goes.
fn row_appears() -> Recording {
    let mut s = Stage::arranged(&tabs_of(&leaves(1), 0));
    s.arrange(&tabs_of(&leaves(2), 0), 1.0)
        .arrange(&tabs_of(&leaves(1), 0), 1.0);
    s.done()
}

/// A person presses Next Tab and Previous Tab.
fn switch() -> Recording {
    let mut s = Stage::arranged(&tabs_of(&leaves(2), 0));
    s.press(Shortcut::NextTab, 0.8)
        .press(Shortcut::PreviousTab, 0.8);
    s.done()
}

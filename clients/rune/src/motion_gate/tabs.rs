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
        cell("tabs/reorder-arrives", reorder_arrives),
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

/// The middle tab of three closes with its terminal; the last slides
/// into its place.
fn closes() -> Recording {
    let mut s = Stage::arranged(&tabs_of(&leaves(3), 0));
    // Its terminal ends with it: its sidebar row leaves too.
    let gone = ResourceId::local(2);
    s.arrange_and(
        &tabs_of(&[leaf(1), leaf(3)], 0),
        move |d| {
            if let Some(topology) = d.connection.topology.as_mut() {
                topology.panes.retain(|p| p.terminal_id != gone);
                topology.resources.retain(|r| r.id != gone);
            }
        },
        1.0,
    );
    s.done()
}

/// Another client moves the last tab first: the tabs and their sidebar
/// rows trade places.
fn reorder_arrives() -> Recording {
    let mut s = Stage::arranged(&tabs_of(&leaves(3), 0));
    s.arrange(&tabs_of(&[leaf(3), leaf(1), leaf(2)], 1), 1.0);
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

//! The tab row: tabs arriving and closing as the session's arrangement
//! changes on the server, the row itself appearing with a second tab and
//! going with it, a person moving tab to tab (the pill slides, the
//! stage changes), and a person dragging a tab along the strip (it rides
//! the pointer, the tabs it passes step aside).

use phux_client_core::layout::LayoutNode;
use phux_config_core::rune::TabBar;
use phux_protocol::ids::ResourceId;
use rune::motion_gate::{AllowRow, Job, Recording};

use super::{Stage, cell, tabs_of};
use crate::keys::Shortcut;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("tabs/arrives", arrives),
        cell("tabs/drag-reorder", drag_reorder),
        cell("tabs/closes", closes),
        cell("tabs/reorder-arrives", reorder_arrives),
        cell("tabs/row-appears", row_appears),
        cell("tabs/switch", switch),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    const FACE: &str = "a tab's face is addressed by its place (`tab-N`, as tests and \
         automation reach it), so a tab a drop moves mounts a new face inside \
         the slot that carries it: the same name and tile in the same place, \
         under a new key";
    vec![
        AllowRow::new("pop-in", "tab-slot-", "tabs/drag-reorder", FACE).max(2),
        AllowRow::new("pop-out", "tab-slot-", "tabs/drag-reorder", FACE).max(2),
    ]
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

/// The first of three tabs held and carried to the middle of the second
/// over 90 frames, a move each frame as a mouse reports one, then let go:
/// the two trade places at once, and the server echoes the move.
fn drag_reorder() -> Recording {
    let tabs = tabs_of(&leaves(3), 0);
    let mut s = Stage::arranged_in(&tabs, super::SIZE, |d| d.settings.tab_bar = TabBar::Top);
    let centre = |s: &Stage, key: &str| {
        let ([x, y, w, h], _) = s.run.rt.presented(key).expect("a tab");
        (x + w / 2.0, y + h / 2.0)
    };
    let ((x, y), (second, _)) = (centre(&s, "tab-0"), centre(&s, "tab-1"));
    s.run.act("down", |rt| rt.pointer_down(x, y));
    let (frames, far) = (90_u8, second - x);
    for i in 1..=frames {
        let dx = far * f32::from(i) / f32::from(frames);
        s.run.act("move", |rt| rt.pointer_move(x + dx, y));
    }
    s.run.play(0.3);
    s.run.act("up", |rt| rt.pointer_up(x + far, y));
    let mut moved = tabs;
    moved.move_group(0, 1);
    s.arrange(&moved, 1.0);
    s.done()
}

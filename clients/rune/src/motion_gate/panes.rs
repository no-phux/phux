//! Panes as the server rearranges them: a split arriving, a pane closing,
//! zoom, and the keyboard moving between panes.

use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_protocol::ids::ResourceId;
use rune::motion_gate::{AllowRow, Job, Recording};

use super::{Stage, cell};
use crate::keys::Shortcut;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("panes/split-arrives", split_arrives),
        cell("panes/close-arrives", close_arrives),
        cell("panes/zoom", zoom),
        cell("panes/focus-moves", focus_moves),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    Vec::new()
}

fn one() -> LayoutNode {
    LayoutNode::Leaf(ResourceId::local(1))
}

fn two(ratio: f32) -> LayoutNode {
    LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio,
        left: Box::new(one()),
        right: Box::new(LayoutNode::Leaf(ResourceId::local(2))),
    }
}

fn split_arrives() -> Recording {
    let mut s = Stage::with(true, |d| d.connection.layout = Some(one()));
    s.arrive(|d| d.connection.layout = Some(two(0.5)), 1.2);
    s.done()
}

fn close_arrives() -> Recording {
    let mut s = Stage::new(true);
    s.arrive(|d| d.connection.layout = Some(one()), 1.2);
    s.done()
}

fn zoom() -> Recording {
    let mut s = Stage::new(true);
    s.arrive(|d| d.connection.zoomed = Some(ResourceId::local(1)), 1.0)
        .arrive(|d| d.connection.zoomed = None, 1.0);
    s.done()
}

fn focus_moves() -> Recording {
    let mut s = Stage::new(true);
    s.press(Shortcut::FocusRight, 0.8)
        .press(Shortcut::FocusLeft, 0.8);
    s.done()
}

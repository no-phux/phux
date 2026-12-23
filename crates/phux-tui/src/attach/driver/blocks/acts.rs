//! What an action of the person's own keymap means here. The actions are
//! those of 1.x, and only some of them are here yet.

use phux_config::keybind::ResolvedAction;
use phux_core::block::Side;

use crate::attach::input_dispatch::args::{direction_arg, index_arg, split_dir_arg};
use crate::layout::{Direction, SplitDir};

/// What to do with a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Does {
    /// It is for the block with the keyboard.
    Type,
    /// Nothing.
    Nothing,
    Detach,
    /// Put a new shell on this side of the block with the keyboard.
    Split(Side),
    NewTab,
    Look(To),
    /// Move through what a block showed before.
    Scroll(By),
    /// Back to what it shows now.
    Return,
    /// It has a meaning in 1.x, and none here yet.
    NotYet(String),
}

/// What to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum To {
    /// The tab so many further, round the end.
    Tab(isize),
    /// The tab in this place, from 0.
    TabAt(usize),
    /// The tab that was looked at before.
    LastTab,
    /// The block on that side.
    Side(Side),
    /// The block so many further in the tab, round the end.
    Block(isize),
    /// The block that had the keyboard before.
    LastBlock,
    /// Only the block with the keyboard, or all of them again.
    Zoom,
}

/// How far to move, up when it is less than 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Lines(isize),
    /// Halves of the block's height.
    Halves(isize),
    Top,
}

/// What an action does. Those that change the keys themselves are
/// [`super::keys::Keys`]'s.
pub(super) fn does(action: &ResolvedAction) -> Does {
    known(action).unwrap_or_else(|| Does::NotYet(action.action.clone()))
}

fn known(action: &ResolvedAction) -> Option<Does> {
    // On another host, or of something that is there already.
    let elsewhere = ["host", "resource"]
        .iter()
        .any(|arg| action.args.contains_key(*arg));
    Some(match action.action.as_str() {
        "detach" => Does::Detach,
        "split-pane" if !elsewhere => Does::Split(match split_dir_arg(action)? {
            SplitDir::Horizontal => Side::Right,
            SplitDir::Vertical => Side::Below,
        }),
        "new-tab" if !elsewhere => Does::NewTab,
        "next-tab" => Does::Look(To::Tab(1)),
        "previous-tab" => Does::Look(To::Tab(-1)),
        "last-tab" => Does::Look(To::LastTab),
        "select-tab" => Does::Look(To::TabAt(index_arg(action)?)),
        "focus-direction" => Does::Look(To::Side(match direction_arg(action)? {
            Direction::Left => Side::Left,
            Direction::Right => Side::Right,
            Direction::Up => Side::Above,
            Direction::Down => Side::Below,
        })),
        "next-pane" => Does::Look(To::Block(1)),
        "previous-pane" => Does::Look(To::Block(-1)),
        "last-pane" => Does::Look(To::LastBlock),
        "toggle-zoom" => Does::Look(To::Zoom),
        _ => return None,
    })
}

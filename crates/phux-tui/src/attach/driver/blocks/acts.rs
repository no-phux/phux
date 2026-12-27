//! What an action of the person's own keymap means here. The actions are
//! those of 1.x, and only some of them are here yet.

use phux_config::keybind::ResolvedAction;
use phux_core::block::Side;

use crate::attach::input_dispatch::args::{
    amount_arg, direction_arg, index_arg, name_arg, split_dir_arg,
};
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
    /// Move the divider next to the block so many cells to that side.
    Resize(Side, u32),
    MoveTab(Place),
    /// Ask, and then end it.
    Close(What),
    /// Call it this, or ask for a name.
    Rename(Called, Option<String>),
    /// Move through what the block showed before, as the action of this name
    /// does.
    Scroll(String),
    /// Select and copy with the keys.
    Copy,
    /// Choose from everything that can be done.
    Commands,
    /// Show another session.
    Go(Go),
    /// It has a meaning in 1.x, and none here yet.
    NotYet(String),
}

/// Which session to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Go {
    /// The one so many further by name, round the end.
    Further(isize),
    /// The one that was on screen before.
    Last,
    /// The one the person chooses from a list.
    Choose,
    Named(String),
    /// A new one of this name, or first ask for a name.
    New(Option<String>),
}

/// What ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    Pane,
    Tab,
    Session,
}

/// What has a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Called {
    Tab,
    Session,
}

/// Where in the row a tab goes. It stops at the ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    At(usize),
    Further(i64),
}

/// What to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum To {
    /// The tab so many further, round the end.
    Tab(isize),
    /// The tab in this place, from 0.
    TabAt(usize),
    /// The same, or the one before when it is on screen already.
    TabOrBack(usize),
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
        "select-tab" => {
            let at = index_arg(action)?;
            let toggles = action.args.get("toggle").and_then(toml::Value::as_bool);
            Does::Look(if toggles == Some(true) {
                To::TabOrBack(at)
            } else {
                To::TabAt(at)
            })
        }
        "focus-direction" => Does::Look(To::Side(side(direction_arg(action)?))),
        "resize-pane" => {
            let (side, by) = (side(direction_arg(action)?), amount_arg(action)?);
            // As in 1.x, less than none goes the other way.
            let side = if by < 0 { side.opposite() } else { side };
            Does::Resize(side, by.unsigned_abs().into())
        }
        "move-tab" => Does::MoveTab(match index_arg(action) {
            Some(at) => Place::At(at),
            None => Place::Further(action.args.get("delta")?.as_integer()?),
        }),
        "kill-pane" => Does::Close(What::Pane),
        "close-tab" => Does::Close(What::Tab),
        "rename-tab" => Does::Rename(Called::Tab, name_arg(action)),
        "session-picker" => Does::Go(Go::Choose),
        "next-session" => Does::Go(Go::Further(1)),
        "previous-session" => Does::Go(Go::Further(-1)),
        "last-session" => Does::Go(Go::Last),
        "switch-session" if !elsewhere => Does::Go(Go::Named(name_arg(action)?)),
        "new-session" if !elsewhere && !action.args.contains_key("cwd") => {
            Does::Go(Go::New(name_arg(action)))
        }
        "kill-session" if action.args.is_empty() => Does::Close(What::Session),
        "rename-session" => Does::Rename(Called::Session, name_arg(action)),
        "next-pane" => Does::Look(To::Block(1)),
        "previous-pane" => Does::Look(To::Block(-1)),
        "last-pane" => Does::Look(To::LastBlock),
        "toggle-zoom" => Does::Look(To::Zoom),
        "copy-mode" => Does::Copy,
        "command-palette" | "show-help" => Does::Commands,
        "scroll-page-up"
        | "scroll-page-down"
        | "scroll-half-page-up"
        | "scroll-half-page-down"
        | "scroll-to-top"
        | "scroll-to-bottom" => Does::Scroll(action.action.clone()),
        _ => return None,
    })
}

const fn side(direction: Direction) -> Side {
    match direction {
        Direction::Left => Side::Left,
        Direction::Right => Side::Right,
        Direction::Up => Side::Above,
        Direction::Down => Side::Below,
    }
}

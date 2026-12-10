//! Rex's client actions as the window's own commands.
//!
//! Each op runs as the matching command does from its chord, so it obeys
//! the same rules (a modal sheet, a phone, a locked tab). An op with no
//! command here answers `unsupported`, which Lua sees as `nil, err`.

use phux_lua::ApiError;
use phux_lua::client::{ClientOp, Direction};
use serde_json::Value;

use crate::desk::Desk;
use crate::keys::Shortcut;

/// The window's command for `op`, if it has one.
pub(super) fn shortcut(op: &ClientOp) -> Option<Shortcut> {
    Some(match op {
        // Rune splits right or down; Rex's left and up open on that side.
        ClientOp::Split(Direction::Left | Direction::Right) => Shortcut::SplitRight,
        ClientOp::Split(Direction::Up | Direction::Down) => Shortcut::SplitDown,
        ClientOp::Focus(direction) => focus(*direction),
        ClientOp::Resize { direction, .. } => resize(*direction),
        ClientOp::FocusNext => Shortcut::NextTerminal,
        ClientOp::FocusPrevious => Shortcut::PreviousTerminal,
        ClientOp::Zoom(None) => Shortcut::ZoomPane,
        ClientOp::ClosePane => Shortcut::CloseTerminal,
        ClientOp::NewTab => Shortcut::NewTerminal,
        ClientOp::CloseTab => Shortcut::CloseTab,
        ClientOp::NextTab => Shortcut::NextTab,
        ClientOp::PreviousTab => Shortcut::PreviousTab,
        ClientOp::GotoTab(n) => {
            Shortcut::Tab(u8::try_from(*n).ok().filter(|n| (1..=9).contains(n))?)
        }
        ClientOp::RenameTab => Shortcut::RenameTab,
        ClientOp::NewSession => Shortcut::NewSession,
        ClientOp::NextSession => Shortcut::NextSession,
        ClientOp::PreviousSession => Shortcut::PreviousSession,
        ClientOp::SwitchSession => Shortcut::SwitchSession,
        ClientOp::Palette => Shortcut::Palette,
        _ => return None,
    })
}

const fn focus(direction: Direction) -> Shortcut {
    match direction {
        Direction::Left => Shortcut::FocusLeft,
        Direction::Right => Shortcut::FocusRight,
        Direction::Up => Shortcut::FocusUp,
        Direction::Down => Shortcut::FocusDown,
    }
}

const fn resize(direction: Direction) -> Shortcut {
    match direction {
        Direction::Left => Shortcut::ResizeLeft,
        Direction::Right => Shortcut::ResizeRight,
        Direction::Up => Shortcut::ResizeUp,
        Direction::Down => Shortcut::ResizeDown,
    }
}

fn perform(desk: &mut Desk, op: &ClientOp, tx: &mut rune::Tx) -> Result<Value, ApiError> {
    let action = shortcut(op).ok_or_else(|| {
        ApiError::new(
            "unsupported",
            format!("{op:?} is not available in the desktop app"),
        )
    })?;
    desk.shortcut(action, tx);
    Ok(Value::Null)
}

/// Run the ops the worker is waiting on. True when any ran.
pub(super) fn poll(desk: &mut Desk, tx: &mut rune::Tx) -> bool {
    let ops = std::mem::take(&mut desk.features.lua.ops);
    let ran = !ops.is_empty();
    for (op, reply) in ops {
        let _ = reply.send(perform(desk, &op, tx));
    }
    ran
}

//! Back and keys while the shell covers the Desk.
//!
//! The shell has no text field, so no key it gets is the terminal's: one
//! that reached the Desk would type into the hidden terminal. Back, and a
//! hardware Esc, step back one level, and leave the app only when there is
//! nothing to step back from.

use rune::{BackGestureEvent, Key, KeyEvent, Tx};

use super::pairing::Stage;
use super::shell::{shell, showing};
use crate::mobile::{self, State};

/// `AppSpec::on_key`: the shell's while it covers the Desk.
pub(crate) fn key(desk: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if showing(desk).is_none() {
        return mobile::rune_host::key(desk, event, tx);
    }
    let leaving =
        (desk.native.as_mut()).is_some_and(|native| std::mem::take(&mut native.back_leaves));
    if event.key != Key::Escape {
        return true;
    }
    !leaving && step_back(desk, tx)
}

/// `App::on_back_gesture`: the shell's while it covers the Desk.
pub(crate) fn back(desk: &mut State, event: BackGestureEvent, tx: &mut Tx) -> bool {
    if showing(desk).is_none() {
        return mobile::rune_host::back(desk, event, tx);
    }
    if event != BackGestureEvent::Committed {
        return false;
    }
    if step_back(desk, tx) {
        return true;
    }
    if let Some(native) = desk.native.as_mut() {
        native.back_leaves = true;
    }
    false
}

/// One level back: a staged pairing or a problem to the start, a pending
/// forget or "Pair another computer" to the list, the list to the open
/// computer. False when there is nothing to step back from.
fn step_back(desk: &mut State, tx: &mut Tx) -> bool {
    let Some(shell) = shell(desk) else {
        return false;
    };
    if !matches!(shell.flow.stage, Stage::Welcome) || shell.flow.problem.is_some() {
        desk.handset_cancel(tx);
    } else if shell.forgetting.is_some() {
        desk.handset_forget(None, false);
    } else if shell.adding {
        desk.handset_add(false);
    } else if shell.current.is_some() {
        desk.handset_close(tx);
    } else {
        return false;
    }
    true
}

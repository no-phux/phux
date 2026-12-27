//! The one notification stack: bottom left on a desktop (top of the stage
//! on a phone), in the kit's notifications region. Nearest the window's
//! foot are the toasts, above them the focused pane's question, above that
//! an update. Compact toast strips open into detail cards (`notice_card`).
//! Every member enters, leaves and makes room on the toast's slot transition, and holds
//! its place by its key; nothing else floats in a corner.

use rune::El;

use crate::desk::Desk;
use crate::desk::notice::ToastInput;
use crate::ui::tokens::Tokens;

/// Every notification there is now, stacked as one (see the module). A
/// phone reads one notice at a time inside the stage (`phone_toast`), and
/// its question stands above the terminal (the phone stage's question). The inbox's
/// footer says the front toast instead while the drawer is open, and the
/// question waits in the drawer.
pub(in crate::ui) fn notices(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    super::phone_toast::view(desk, t)
}

pub(super) fn toast_hover(desk: &mut Desk, inside: bool, tx: &mut rune::Tx) {
    let input = if inside {
        ToastInput::PointerOver
    } else {
        ToastInput::PointerLeft
    };
    desk.toast_input(input, tx);
}

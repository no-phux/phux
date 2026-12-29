//! What a person allows in System Settings before phux may show and use what is
//! on their screen. Nothing is asked for until somebody opens such a tile.

use std::sync::atomic::{AtomicBool, Ordering};

use accessibility::{AXUIElement, AXUIElementAttributes as _, Error};
use core_graphics::access::ScreenCaptureAccess;

const SEE: &str = "this Mac does not let phux see its screen yet. Switch on phux Server in System \
    Settings, Privacy & Security, Screen & System Audio Recording, and open this again. \
    `phux server permissions` says what is allowed";
const ACT: &str = "this Mac does not let phux type and click yet. Switch on phux Server in System \
    Settings, Privacy & Security, Accessibility. `phux server permissions` says what is allowed";

/// macOS said no to this process, and says so for as long as it lives, whatever
/// the person allows meanwhile.
static IS_REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether phux may see the screen. macOS itself asks the person, once.
pub(super) fn sees() -> Result<(), &'static str> {
    let access = ScreenCaptureAccess;
    let is_on = access.preflight() || access.request();
    IS_REFUSED.store(!is_on, Ordering::Relaxed);
    if is_on { Ok(()) } else { Err(SEE) }
}

/// Whether only another process can hear that phux may see the screen now.
pub(crate) fn is_refused() -> bool {
    IS_REFUSED.load(Ordering::Relaxed)
}

/// Whether phux may type and click, and read what is in a window. What it does
/// without that is lost, and nothing says so.
pub(super) fn acts() -> Result<(), &'static str> {
    let role = AXUIElement::system_wide().role();
    let is_off = matches!(role, Err(Error::Ax(accessibility_sys::kAXErrorAPIDisabled)));
    if is_off { Err(ACT) } else { Ok(()) }
}

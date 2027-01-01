//! Whether a person could see the screen of this Mac now.

use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType};
use objc2_core_graphics::CGSessionCopyCurrentDictionary;

/// Whether the Mac waits for a password.
#[must_use]
pub fn is_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else {
        return false;
    };
    // SAFETY: it is documented to be a dictionary whose keys are strings, and what
    // is in it is only taken for what it says it is.
    let session: CFRetained<CFDictionary<CFString, CFType>> =
        unsafe { CFRetained::cast_unchecked(session) };
    // It is only there while it is locked. Apple has no name for it in its headers.
    let locked = session.get(&CFString::from_static_str("CGSSessionScreenIsLocked"));
    locked
        .and_then(|locked| locked.downcast::<CFBoolean>().ok())
        .is_some_and(|locked| locked.as_bool())
}

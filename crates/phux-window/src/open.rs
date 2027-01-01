//! Opening one.

use phux_client::blocks::{LinkError, opening};
use phux_client_core::blocks::Opening;

use crate::declare::{APP, CREATOR, Of, Open, Options, SCREEN, WINDOW};

/// A screen of its own, as `options` say.
///
/// # Errors
///
/// When they cannot be written.
pub fn app(options: &Options) -> Result<Opening, LinkError> {
    opening(CREATOR, APP, options)
}

/// The screen of whoever sits at that computer.
///
/// # Errors
///
/// When `of` cannot be written.
pub fn screen(of: &Of) -> Result<Opening, LinkError> {
    opening(CREATOR, SCREEN, of)
}

/// One window that is open already at that computer, a Mac.
///
/// # Errors
///
/// When `open` cannot be written.
pub fn window(open: &Open) -> Result<Opening, LinkError> {
    opening(CREATOR, WINDOW, open)
}

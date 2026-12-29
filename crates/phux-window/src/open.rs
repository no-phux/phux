//! Opening one.

use phux_client::blocks::LinkError;
use phux_client_core::blocks::Opening;
use phux_core::block::{FlavorRef, Opaque};

use serde::Serialize;

use crate::declare::{APP, CREATOR, FORMAT, Of, Open, Options, SCREEN, WINDOW};

/// A screen of its own, as `options` say.
///
/// # Errors
///
/// When they cannot be written.
pub fn app(options: &Options) -> Result<Opening, LinkError> {
    opens(APP, options)
}

/// The screen of whoever sits at that computer.
///
/// # Errors
///
/// When `of` cannot be written.
pub fn screen(of: &Of) -> Result<Opening, LinkError> {
    opens(SCREEN, of)
}

/// One window that is open already at that computer, a Mac.
///
/// # Errors
///
/// When `open` cannot be written.
pub fn window(open: &Open) -> Result<Opening, LinkError> {
    opens(WINDOW, open)
}

fn opens(flavor: &str, options: &impl Serialize) -> Result<Opening, LinkError> {
    let broken = |why: &dyn std::fmt::Display| LinkError::Nonsense(why.to_string());
    let flavor = FlavorRef {
        creator: CREATOR.parse().map_err(|why| broken(&why))?,
        flavor: flavor.parse().map_err(|why| broken(&why))?,
        from: None,
        base: None,
    };
    let bytes = serde_json::to_vec(options).map_err(|why| broken(&why))?;
    let options = Opaque {
        format: FORMAT.into(),
        bytes: bytes.into(),
    };
    Ok(Opening::new(flavor, options))
}

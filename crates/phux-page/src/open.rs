//! Opening a page.

use phux_client::blocks::LinkError;
use phux_client_core::blocks::Opening;
use phux_core::block::{FlavorRef, Opaque};

use crate::declare::{CREATOR, FLAVOR, FORMAT, Options};

/// A page at `url`.
///
/// # Errors
///
/// When they cannot be written.
pub fn opening(url: &str) -> Result<Opening, LinkError> {
    let broken = |why: &dyn std::fmt::Display| LinkError::Nonsense(why.to_string());
    let flavor = FlavorRef {
        creator: CREATOR.parse().map_err(|why| broken(&why))?,
        flavor: FLAVOR.parse().map_err(|why| broken(&why))?,
        from: None,
        base: None,
    };
    let options = Opaque {
        format: FORMAT.into(),
        bytes: serde_json::to_vec(&Options {
            url: url.to_owned(),
        })
        .map_err(|why| broken(&why))?
        .into(),
    };
    Ok(Opening::new(flavor, options))
}

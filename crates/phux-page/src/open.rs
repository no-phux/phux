//! Opening a page or a document.

use phux_client::blocks::LinkError;
use phux_client_core::blocks::Opening;
use phux_core::block::{FlavorRef, Opaque};
use serde::Serialize;

use crate::declare::{CREATOR, DOCUMENT, FLAVOR, FORMAT, Options};
use crate::document::Options as Named;

/// A page at `url`.
///
/// # Errors
///
/// When they cannot be written.
pub fn opening(url: &str) -> Result<Opening, LinkError> {
    let options = Options {
        url: url.to_owned(),
        ..Options::default()
    };
    open(FLAVOR, &options)
}

/// A page called `name` without an address, which is empty until its HTML is
/// [written](crate::WRITE).
///
/// # Errors
///
/// When they cannot be written.
pub fn showing(name: &str, network: bool) -> Result<Opening, LinkError> {
    let options = Options {
        shown: Some(name.to_owned()),
        network,
        ..Options::default()
    };
    open(FLAVOR, &options)
}

/// A document called `name`, which is empty until it is [written](crate::WRITE).
///
/// # Errors
///
/// When they cannot be written.
pub fn document(name: &str) -> Result<Opening, LinkError> {
    let name = name.to_owned();
    open(DOCUMENT, &Named { name })
}

fn open(flavor: &str, options: &impl Serialize) -> Result<Opening, LinkError> {
    let broken = |why: &dyn std::fmt::Display| LinkError::Nonsense(why.to_string());
    let flavor = FlavorRef {
        creator: CREATOR.parse().map_err(|why| broken(&why))?,
        flavor: flavor.parse().map_err(|why| broken(&why))?,
        from: None,
        base: None,
    };
    let options = Opaque {
        format: FORMAT.into(),
        bytes: serde_json::to_vec(options)
            .map_err(|why| broken(&why))?
            .into(),
    };
    Ok(Opening::new(flavor, options))
}

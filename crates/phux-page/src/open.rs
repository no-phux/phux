//! Opening a page, from any program that has a connection to the server.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use phux_client::blocks::{Link, LinkError};
use phux_client_core::blocks::{Opening, Request};
use phux_core::block::{FlavorRef, Opaque};
use phux_protocol::v2 as wire;

use crate::declare::{CREATOR, FLAVOR, FORMAT, Options};

/// How long the program that has the pages may take to be there.
const STARTS_WITHIN: Duration = Duration::from_secs(10);
const LOOKS_EVERY: Duration = Duration::from_millis(50);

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

/// Whether `block` is a page.
#[must_use]
pub fn is_page(block: &Opening) -> bool {
    block.block.made_by.creator.as_str() == CREATOR
}

/// Ask for what opens a page. If nobody is there who makes pages, `phux` is
/// started to: it stays for all pages of this server, and ends a minute after
/// the last one was closed.
///
/// # Errors
///
/// [`LinkError`].
pub async fn make(
    link: &mut Link,
    phux: &OsStr,
    socket: &Path,
    operation: Option<wire::OperationId>,
    request: &Request,
) -> Result<wire::Applied, LinkError> {
    let began = Instant::now();
    let mut is_started = false;
    loop {
        let asked = match operation {
            Some(operation) => link.done_as(operation, request).await,
            None => link.done(request).await,
        };
        match asked {
            Err(why) if is_away(&why) && began.elapsed() < STARTS_WITHIN => {}
            answer => return answer,
        }
        if !std::mem::replace(&mut is_started, true) {
            start(phux, socket)?;
        }
        tokio::time::sleep(LOOKS_EVERY).await;
    }
}

/// Whether nobody is there who makes what was asked for.
fn is_away(why: &LinkError) -> bool {
    let LinkError::Refused(failed) = why else {
        return false;
    };
    let refusal = failed.refusal.as_ref();
    refusal.is_some_and(|refusal| refusal.reason == "creator_away")
}

/// Two that are started at once are no harm: the server takes one, and the
/// other ends.
fn start(phux: &OsStr, socket: &Path) -> std::io::Result<()> {
    let mut command = std::process::Command::new(phux);
    command
        .arg("--socket")
        .arg(socket)
        .args(["creator", "page"]);
    command.stdin(Stdio::null()).stdout(Stdio::null());
    command.stderr(Stdio::null()).spawn().map(drop)
}

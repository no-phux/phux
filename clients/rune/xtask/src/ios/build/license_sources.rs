//! `ios license-sources INVENTORY`: reproduce the small public-source license
//! manifest (ios/Tailnet/license-sources.json) from the SDK inventory.
//!
//! Input: scripts/licenses/tailscalekit.json from no-phux/phux-mobile commit
//! bbf510b1a5ec0d939f0a5f39b3165f620f5d0971. The build fetches only the pinned
//! public upstream license texts, not that private repository or any app code.

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Parser;
use serde::Deserialize;

use super::run::sha256;
use super::tailnet::{GO_VERSION, Inventory, Module, TAILSCALE_REVISION};

const INVENTORY_SHA256: &str = "616afdd686ed6fcb59ca98481e92e75783ab20dd627ed2e285cc8c3c90eb9cd4";

/// Reproduce the small public-source license manifest from the SDK inventory.
#[derive(Debug, Parser)]
#[command(name = "cargo xtask ios license-sources")]
struct Args {
    inventory: PathBuf,
}

#[derive(Deserialize)]
struct Record {
    name: String,
    version: String,
    license: String,
    text: String,
}

pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let args = Args::parse_from(std::iter::once("ios license-sources".to_owned()).chain(args));
    print!("{}", generate(&std::fs::read(&args.inventory)?)?);
    Ok(0)
}

/// The manifest for the pinned inventory `data`.
fn generate(data: &[u8]) -> Result<String> {
    if sha256(data) != INVENTORY_SHA256 {
        bail!("not the pinned TailscaleKit license inventory");
    }
    let records: Vec<Record> = serde_json::from_slice(data)?;
    let version = |name: &str| {
        records
            .iter()
            .rev()
            .find(|r| r.name == name)
            .map(|r| r.version.as_str())
    };
    if version("libtailscale") != Some(&TAILSCALE_REVISION[..12])
        || version("go") != Some(GO_VERSION)
    {
        bail!("TailscaleKit or Go version mismatch");
    }
    render(&Inventory {
        artifact_revision: TAILSCALE_REVISION.into(),
        go_version: GO_VERSION.into(),
        sha256: INVENTORY_SHA256.into(),
        modules: records
            .into_iter()
            .map(|r| Module {
                text_sha256: sha256(r.text.as_bytes()),
                name: r.name,
                version: r.version,
                license: r.license,
            })
            .collect(),
    })
}

/// The manifest's committed text.
pub(crate) fn render(inventory: &Inventory) -> Result<String> {
    Ok(serde_json::to_string_pretty(inventory)? + "\n")
}

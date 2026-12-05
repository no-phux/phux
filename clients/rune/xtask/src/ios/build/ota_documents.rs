//! Side-effect-free access to the exact OTA packager's shared renderer.

use anyhow::Result;
use clap::Parser;
use serde_json::json;

use super::ota::site_documents;

/// Render the OTA HTML and manifest to schema-1 JSON on stdout; no files or tools.
#[derive(Debug, Parser)]
#[command(name = "cargo xtask ios ota-documents")]
struct Args {
    /// HTTPS directory without credentials, query or fragment.
    #[arg(long)]
    base_url: String,
    /// The bundle build version, not the marketing version.
    #[arg(long)]
    version: String,
}

pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let args = Args::parse_from(std::iter::once("ios ota-documents".to_owned()).chain(args));
    println!("{}", render(&args.base_url, &args.version)?);
    Ok(0)
}

/// JSON strings preserve the renderer's exact UTF-8 bytes after JSON decoding.
pub(crate) fn render(base_url: &str, version: &str) -> Result<String> {
    let (manifest, html) = site_documents(base_url, version)?;
    let mut xml = Vec::new();
    manifest.to_writer_xml(&mut xml)?;
    let manifest_xml = String::from_utf8(xml)?;
    Ok(serde_json::to_string(&json!({
        "schema": 1, "manifest_xml": manifest_xml, "html": html,
    }))?)
}

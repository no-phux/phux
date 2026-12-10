//! The native iOS app: `ios build`, `ios qualify`, `ios package-ota`,
//! `ios serve-ota` and `ios license-sources`.

pub(crate) mod build;
pub(crate) mod qualify;

use crate::cli::Usage;

const USAGE: &str =
    "usage: cargo xtask ios build|qualify|package-ota|serve-ota|license-sources [args...]";

pub(crate) fn main(args: Vec<String>) -> anyhow::Result<u8> {
    let mut args = args.into_iter();
    let command = args.next().unwrap_or_default();
    let rest = args.collect();
    match command.as_str() {
        "build" => Ok(build::main(rest)?),
        "qualify" => Ok(qualify::main(rest)?),
        // Internal: the qualification lane's raw parent pane program.
        "qualify-sink" => Ok(qualify::sink::main(rest)?),
        "package-ota" => Ok(build::package_ota_main(rest)?),
        "serve-ota" => Ok(build::serve_ota_main(rest)?),
        "license-sources" => Ok(build::license_sources_main(rest)?),
        _ => Err(Usage(USAGE).into()),
    }
}

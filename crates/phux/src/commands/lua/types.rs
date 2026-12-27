//! Lua Language Server definitions for the Rex runtime.

use std::path::Path;
use std::process::ExitCode;

/// The definitions this version prints.
const TYPES: &str = include_str!("../../../lua/rex.d.lua");

pub(super) fn run(check: Option<&Path>) -> ExitCode {
    let Some(path) = check else {
        crate::output::bytes(TYPES.as_bytes());
        return ExitCode::SUCCESS;
    };
    match std::fs::read(path) {
        Ok(bytes) if bytes == TYPES.as_bytes() => ExitCode::SUCCESS,
        Ok(_) => {
            error!(
                "{} is stale; regenerate it with `phux lua types`",
                path.display()
            );
            ExitCode::FAILURE
        }
        Err(err) => {
            error!("cannot read {}: {err}", path.display());
            ExitCode::FAILURE
        }
    }
}

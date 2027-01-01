//! What the commands drive their async calls on.

use std::process::ExitCode;

/// Build a current-thread tokio runtime, or print why and return the
/// failure exit code.
pub(crate) fn cli_runtime() -> Result<tokio::runtime::Runtime, ExitCode> {
    build_cli_runtime().map_err(|err| {
        error!("failed to build runtime: {err}");
        ExitCode::FAILURE
    })
}

/// A current-thread tokio runtime with IO and time enabled, the one every
/// blocking CLI path drives its async client calls on.
pub(crate) fn build_cli_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

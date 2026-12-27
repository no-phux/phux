//! `phux creator window`: what holds the programs with windows of a 2.0 server.

use std::path::Path;
use std::process::ExitCode;

#[cfg(target_os = "linux")]
pub(super) fn run(runtime: &tokio::runtime::Runtime, socket: &Path) -> ExitCode {
    // As for pages, it goes on when the pane that one was opened from closes.
    let _ = rustix::process::setsid();
    match runtime.block_on(phux_window::run(socket)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            error!("creator window: {why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) fn run(_: &tokio::runtime::Runtime, _: &Path) -> ExitCode {
    error!("creator window: only a computer with Linux has screens for programs");
    ExitCode::FAILURE
}

//! `phux creator document`: what holds the texts and pictures of the server.

use std::path::Path;
use std::process::ExitCode;

pub(super) fn run(runtime: &tokio::runtime::Runtime, socket: &Path) -> ExitCode {
    // It goes on when the pane that one was opened from is closed.
    let _ = rustix::process::setsid();
    match runtime.block_on(phux_document::run(socket)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            error!("creator document: {why}");
            ExitCode::FAILURE
        }
    }
}

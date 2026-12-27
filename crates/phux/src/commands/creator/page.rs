//! `phux creator page`: what holds the browser pages of a 2.0 server.

use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;

pub(super) fn run(runtime: &tokio::runtime::Runtime, socket: &Path) -> ExitCode {
    // It goes on when the pane that a page was opened from is closed. One that
    // a person started leads its group already, and ends with its terminal.
    let _ = rustix::process::setsid();
    match runtime.block_on(phux_page::run(socket, Rc::new(browser))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            error!("creator page: {why}");
            ExitCode::FAILURE
        }
    }
}

/// What shows web pages here, read again for each page.
fn browser() -> Result<Vec<String>, String> {
    let config = phux_config::loader::load().map_err(|why| {
        // Whoever sees the tile reads the answer, and this names files.
        error!("config.toml: {why}");
        "the settings on this computer can't be read".to_owned()
    })?;
    Ok(config.defaults.browser.unwrap_or_default())
}

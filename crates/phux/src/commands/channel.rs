//! `phux channel` — show or switch the release channel.
//!
//! Bare `phux channel` is `phux update --check` with the channel on the first
//! line of the human view. `phux channel <name>` persists that channel and perform the update. The trust path is the updater's.

use std::path::PathBuf;
use std::process::ExitCode;

use super::update::{UpdateOpts, run_update};

/// Show the current channel, or switch to `channel` and install it.
pub(crate) fn run(args: crate::commands::ChannelArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::ChannelArgs { channel, json } = args;
    run_update(
        &UpdateOpts {
            check: channel.is_none(),
            channel,
            json: json.json,
            ..UpdateOpts::default()
        },
        socket.as_deref(),
    )
}

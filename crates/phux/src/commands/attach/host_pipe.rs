//! `phux host-pipe`: a registered host's server behind a socket that a client
//! listens on, as the Blood desktop app does: it only speaks to sockets, and
//! routes, pins, tokens and keys stay in this process ([`phux_edge::pipe`]).
//!
//! A client that comes back by itself starts nothing there. It asks for that
//! when a person opens the computer.
//!
//! Without a socket it only opens the way, from a terminal in which ssh may
//! ask. The way stays open a while for the pipes that come after it.

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;

use phux_client::attach::NoServer;
use phux_edge::pipe::{carry, sign_in};

pub(crate) fn run(host: &str, socket: Option<&Path>, no_server: NoServer) -> ExitCode {
    let runtime = match crate::commands::cli_runtime() {
        Ok(runtime) => runtime,
        Err(code) => return code,
    };
    let opens = || {
        let opened = runtime.block_on(sign_in(host));
        opened.map_err(|why| format!("{host}: {why}"))
    };
    let carries = |socket: &Path| {
        UnixStream::connect(socket)
            .and_then(|near| runtime.block_on(carry(host, near, no_server)))
            .map_err(|why| format!("host-pipe: {}: {why}", socket.display()))
    };
    if let Err(why) = socket.map_or_else(opens, carries) {
        error!("{why}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

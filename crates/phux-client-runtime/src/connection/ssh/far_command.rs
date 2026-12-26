//! What ssh runs on the other computer.

use super::shell_quote;
use crate::dial::NoServer;

/// What `phux stdio-bridge` says there when no server runs, for whoever
/// started it to tell that from a connection that failed.
pub const NO_SERVER: &str = "cannot connect to server socket";
/// It adds this when a 1.x server still runs there, beside where a 2.0 one would.
pub const OLD_SERVER: &str = "a phux 1.x server runs there";

/// Bridge to the server's socket there, after what is to happen when there is
/// no server. One that is started gets no session of its own. A phux from
/// before `--no-seed` is asked without it.
///
/// The shell ssh starts reads no interactive profile, where the installer
/// puts phux on `PATH`, so the places it installs to are searched last
/// (`scripts/install.sh`: its default directory, then those `has_cli` knows).
/// `sh` runs it whatever the login shell is; the program is its `$0`. An older
/// phux refuses `--no-seed` with status 2, and only then starts its server
/// with a session.
pub(super) fn remote_command(remote_phux: &str, no_server: NoServer) -> String {
    const PATH: &str = r#"PATH="$PATH:${PHUX_INSTALL_DIR:-$HOME/.local/bin}:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin"; export PATH;"#;
    const START: &str = r#" "$0" server --ensure --no-seed >/dev/null 2>&1 || [ $? != 2 ] || "$0" server --ensure >/dev/null 2>&1;"#;
    let start = match no_server {
        NoServer::Start => START,
        NoServer::Say => "",
    };
    let phux = shell_quote(remote_phux);
    format!(r#"sh -c '{PATH}{start} exec "$0" stdio-bridge' {phux}"#)
}

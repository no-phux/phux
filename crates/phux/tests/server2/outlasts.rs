//! What a server and what it showed come through.

use crate::cli::{phux, shows, with};
use crate::server::Server;

#[test]
fn a_hang_up_ends_no_server() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let pid = || phux(&server, &["status", "--json"]).json()["pid"].clone();
    let before = pid();
    server.hang_up();
    phux(&server, &["send-keys", &at, "still", "Enter"]).ok();
    shows(&server, &at, "still\nstill");
    assert_eq!(pid(), before);
}

//! Keeping the computer awake goes on over an upgrade.

use std::time::Duration;

use phux_core::OperationId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{JSON, KEEP_AWAKE};

use super::upgrade;
use crate::cli::{phux, with};
use crate::client::{Client, rand_bytes};
use crate::server::{Server, until, until_within};

/// What a client chose and who works are known at once, not when it is looked at next.
#[test]
fn it_keeps_the_computer_awake_as_before() {
    let server = Server::new();
    let says = "printf '\\033]7501;state=working:app=mytool\\033\\\\'; exec cat";
    with(&server, "work", &["/bin/sh", "-c", says]);
    let mut client = Client::new(&server.socket());
    let mut choose = || {
        let args = wire::Opaque::new(JSON, r#"{"mode":"while-agents-work"}"#.to_owned());
        let operation = OperationId::from_bytes(rand_bytes());
        client.call(wire::Target::Host, KEEP_AWAKE, args, operation, false)
    };
    let awake = || {
        let awake = phux(&server, &["status", "--json"]).json()["keep_awake"].clone();
        (awake["mode"] == "while-agents-work" && awake["working"] == 1).then_some(())
    };
    until("it works", || {
        choose().ok()?;
        awake()
    });
    upgrade(&server);
    // The server looks again by itself every 15 seconds.
    until_within(Duration::from_secs(5), "it still works", awake);
}

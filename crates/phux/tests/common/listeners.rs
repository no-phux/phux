//! Discover the port a spawned server's remote listener actually bound.

#![allow(
    dead_code,
    reason = "shared integration-test helpers are used per test binary"
)]
#![allow(unreachable_pub, reason = "shared by sibling integration-test crates")]
#![allow(clippy::expect_used, clippy::panic, reason = "test harness")]

use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};

pub use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport};

const DEADLINE: Duration = Duration::from_secs(30);

/// The loopback bind spec that lets the kernel pick the port.
pub const LOOPBACK_ANY_PORT: &str = "127.0.0.1:0";

/// The address `transport`'s listener bound on the server at `socket`,
/// retrying until the server answers. Panics when it never answers, or when
/// that listener was not configured or did not bind.
pub fn bound_listener_addr(socket: &Path, transport: RemoteListenerTransport) -> SocketAddr {
    let report = listener_report(socket);
    let slot = report
        .iter()
        .find(|slot| slot.transport == transport)
        .unwrap_or_else(|| panic!("no {transport} listener in {report:?}"));
    assert!(
        slot.bound,
        "the {transport} listener did not bind: {slot:?}"
    );
    slot.addr
        .as_deref()
        .and_then(|addr| addr.parse().ok())
        .unwrap_or_else(|| panic!("the {transport} listener reported no address: {slot:?}"))
}

/// The remote-listener report of the server at `socket`, retrying until the
/// server answers. Panics when it never answers.
pub fn listener_report(socket: &Path) -> Vec<RemoteListenerSlot> {
    let start = Instant::now();
    loop {
        let mut status = crate::common::phux_cmd(crate::runner::phux_bin());
        status.args(["status", "--json", "--socket"]).arg(socket);
        let output = status.output().expect("phux status");
        if output.status.success() {
            let mut status: serde_json::Value =
                serde_json::from_slice(&output.stdout).expect("status is JSON");
            return serde_json::from_value(status["remote_listeners"].take()).expect("listeners");
        }
        assert!(
            start.elapsed() < DEADLINE,
            "the server at {} never answered: {output:?}",
            socket.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

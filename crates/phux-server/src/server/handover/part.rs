//! How the server parts from its clients when it ends.

use std::time::Duration;

use phux_protocol::wire::frame::DetachReason;

use super::{Host, LEAVES_WITHIN, LOOK_AGAIN};

/// How soon the end comes for which [`RETURNS`](phux_protocol::v2::host::RETURNS) was said.
const RETURNS_WITHIN: Duration = Duration::from_secs(10);

/// The server ends. Its clients hear so and hang up: one that only lost its
/// connection would try again.
pub(in crate::server) async fn part(host: &Host) {
    host.with(|server, _| {
        let said = server.returns;
        let why = if said.is_some_and(|said| said.elapsed() < RETURNS_WITHIN) {
            DetachReason::Restarting
        } else {
            DetachReason::ServerShutdown
        };
        for client in server.clients.values() {
            client.out.part(why);
        }
    });
    host.until(LEAVES_WITHIN, |server| server.clients.is_empty())
        .await;
    part_links(host).await;
}

/// The last clients had their word over these links. It may still be on its
/// way.
pub(super) async fn part_links(host: &Host) {
    if let Some(links) = host.with(|server, _| server.links.clone()) {
        drop(tokio::time::timeout(LEAVES_WITHIN, links.heard()).await);
        links.part();
        // Their connections still have to say it.
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

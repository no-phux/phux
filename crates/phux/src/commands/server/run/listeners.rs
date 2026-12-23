//! The network listeners a server attaches besides its local socket.

use phux_server::ServerRuntime;

/// Attach the optional network listeners the flags asked for, and the iroh
/// endpoint when `[iroh] enabled`.
pub(super) fn with_network_listeners(
    mut server: ServerRuntime,
    listen: Option<std::net::SocketAddr>,
    quic: Option<std::net::SocketAddr>,
    iroh: Option<Vec<phux_dial::iroh::RelayUrl>>,
) -> ServerRuntime {
    if let Some(relays) = iroh {
        server = server.iroh(phux_server::transport::iroh::IrohListen {
            relays,
            ..phux_server::transport::iroh::IrohListen::public()
        });
    }
    if let Some(addr) = listen {
        server = server.listen_ws(addr);
    }
    if let Some(addr) = quic {
        server = server.listen_quic(addr);
    }
    server
}

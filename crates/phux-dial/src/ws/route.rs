use super::{DialError, TcpStream, WsPhase, WsTarget};

pub(super) async fn connect(
    target: &WsTarget,
    host: &str,
    observe: &(impl Fn(WsPhase) + Sync),
) -> Result<TcpStream, DialError> {
    let policy = crate::network::MachinePolicy::read();
    policy.hostname(host).map_err(DialError::Io)?;
    #[cfg(unix)]
    if let Some(plugin) = policy
        .ws_plugin(false)
        .map_err(|e| DialError::Connect(e.to_string()))?
    {
        policy
            .address(false, host.parse().ok())
            .map_err(DialError::Io)?;
        observe(WsPhase::TcpConnect);
        let stream = Box::pin(crate::network_plugin::dial(plugin, host, target.port))
            .await
            .map_err(|e| {
                DialError::Connect(format!("network plugin {}: {e}", plugin.path.display()))
            })?;
        // For CONNECT this is the proxy. Check before TLS or credentials
        // cross the handed-off descriptor, even with plugin-owned DNS.
        let peer = stream.peer_addr().map_err(DialError::Io)?;
        policy
            .address(false, Some(peer.ip()))
            .map_err(DialError::Io)?;
        return Ok(stream);
    }
    observe(WsPhase::Resolve);
    let addresses: Vec<_> = tokio::net::lookup_host((host, target.port))
        .await
        .map_err(|err| {
            DialError::Unreachable(format!(
                "dial {}: name resolution failed: {err}",
                target.addr_label()
            ))
        })?
        .collect();
    for addr in &addresses {
        policy
            .address(false, Some(addr.ip()))
            .map_err(DialError::Io)?;
    }
    observe(WsPhase::TcpConnect);
    TcpStream::connect(&addresses[..]).await.map_err(|err| {
        let msg = format!("dial {}: {err}", target.addr_label());
        if crate::is_reachability_io(&err) {
            DialError::Unreachable(msg)
        } else {
            DialError::Connect(msg)
        }
    })
}

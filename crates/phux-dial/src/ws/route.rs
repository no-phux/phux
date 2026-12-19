use super::{DialError, TcpStream, WsPhase, WsTarget};

pub(super) async fn connect(
    target: &WsTarget,
    host: &str,
    observe: &(impl Fn(WsPhase) + Sync),
) -> Result<TcpStream, DialError> {
    #[cfg(unix)]
    if let Some(plugin) = phux_config::machine_policy::MachinePolicy::read()
        .ws_plugin(false)
        .map_err(|e| DialError::Connect(e.to_string()))?
    {
        observe(WsPhase::TcpConnect);
        return crate::network_plugin::dial(plugin, host, target.port)
            .await
            .map_err(|e| {
                DialError::Connect(format!("network plugin {}: {e}", plugin.path.display()))
            });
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

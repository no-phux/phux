//! `phux resource show|wait|methods` (PHA-406): the resource noun.
//!
//! Each verb is a thin projection over `phux_client::resource`, which owns
//! the wire work and the `--json` documents the MCP adapter shares. This
//! file owns TARGET resolution, the exit-code mapping, and the human text.

/// `ports: 127.0.0.1:5173 (pid 43), [::]:3000 (pid 9)`; nothing when the
/// pane listens on none.
pub(crate) fn ports_line(ports: &[phux_client::ports::ListeningPort]) -> Option<String> {
    if ports.is_empty() {
        return None;
    }
    let listed: Vec<String> = ports
        .iter()
        .map(|entry| {
            let address = std::net::SocketAddr::new(entry.address, entry.port);
            format!("{address} (pid {})", entry.pid)
        })
        .collect();
    Some(format!("ports: {}", listed.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_print_as_socket_addresses_and_none_says_nothing() {
        let ports = phux_client::ports::parse_ports(
            br#"{"ports":[{"port":3000,"address":"::","family":"ipv6","pid":9},
                {"port":5173,"address":"127.0.0.1","family":"ipv4","pid":43}]}"#,
        )
        .expect("parses");
        assert_eq!(
            ports_line(&ports).as_deref(),
            Some("ports: [::]:3000 (pid 9), 127.0.0.1:5173 (pid 43)")
        );
        assert_eq!(ports_line(&[]), None);
    }

}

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
    fn a_viewer_list_prints_only_when_someone_watches() {
        let nobody = serde_json::json!({ "viewers": [] });
        assert_eq!(human_field(&nobody, "viewers"), None);
        let watched = serde_json::json!({ "viewers": [5, 6] });
        assert_eq!(
            human_field(&watched, "viewers").as_deref(),
            Some("viewers: [5,6]")
        );
    }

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

    #[test]
    fn program_status_human_output_disarms_bidi_without_changing_json() {
        let document = serde_json::json!({
            "program_status": { "active": { "msg": "approve \u{202e}prod\u{202c}" } }
        });
        let line = human_field(&document, "program_status").unwrap();
        assert!(!line.chars().any(phux_protocol::text::is_bidi_control));
        assert!(line.contains("approve prod"));
        assert_eq!(
            document["program_status"]["active"]["msg"],
            "approve \u{202e}prod\u{202c}"
        );
    }

    #[test]
    fn wait_outcomes_map_to_the_documented_exit_codes() {
        assert_eq!(wait_exit_code(WaitOutcome::Exited), 0);
        assert_eq!(wait_exit_code(WaitOutcome::Gone), 1);
        assert_eq!(wait_exit_code(WaitOutcome::TimedOut), 124);
    }

    #[test]
    fn a_malformed_cursor_is_a_usage_error_before_any_connection() {
        let socket = std::path::Path::new("/nonexistent/phux.sock");
        let code = run_wait(socket, "@1", Some(1), Some("not-a-cursor"), true);
        assert_eq!(code, ExitCode::from(EXIT_USAGE));
    }
}

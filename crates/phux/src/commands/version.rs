//! `phux version` — the package and protocol versions of this client and of
//! the server it reaches, the facts a bug report needs in one place.
//!
//! The server's protocol comes from `HELLO_OK`, its package version from
//! `phux whoami`'s record. A server too old for that record reports its
//! protocol only. The target resolves as `phux whoami` resolves it, so
//! `--remote HOST` reports that host's server.

/// Build metadata distinguishes next commits but cannot order them.
pub(super) fn package(label: &str) -> Option<phux_client_runtime::release::Version> {
    let package = label.split_once('+').map_or(label, |(version, _)| version);
    phux_client_runtime::release::Version::parse(package)
}

#[cfg(test)]
mod tests {
    use super::{Server, document, prose_lines};

    #[test]
    fn prose_names_both_sides_and_marks_an_unknown_server_version() {
        let server = Server {
            version: None,
            protocol: (1, 2, 3),
        };
        let lines = prose_lines(Some(&server));
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("Client version:   "));
        assert_eq!(lines[2], "Server version:   unknown");
        assert_eq!(lines[3], "Server protocol:  1.2.3");
        assert_eq!(prose_lines(None).len(), 2, "no server, client lines only");

        let doc = document(&server);
        assert!(doc["server"]["version"].is_null());
        assert_eq!(doc["server"]["protocol"]["minor"], 2);
    }
}

//! `phux whoami` — who this connection is to the server it reaches.
//!
//! One `GET_METADATA` of the read-only `phux.whoami/v1` Global key, which the
//! server answers from the connection's own identity: the principal and
//! credential id of a bearer connection, the kernel peer uid of a Unix-socket
//! one, the auth route, and the OS user and host the server runs as. The verb
//! reads and prints, with the pane this process is confirmed to run in. It never changes identity: a phux server never switches
//! users, so the serving user is also the user every pane runs as.
//!
//! The target is the local socket or a `--remote` host, resolved exactly as
//! `phux ls` resolves it (`server_target`), so `phux whoami --remote me@mini`
//! reports what that dial authenticated as there.

#[cfg(test)]
mod tests {
    use phux_protocol::wire::frame::{ServingUser, WhoamiRecord};

    use phux_client::own_pane::{Certainty, Doubt, OwnPane};

    use super::{pane_line, prose_lines, with_pane};

    fn bearer_record() -> WhoamiRecord {
        WhoamiRecord {
            schema_version: 1,
            principal: Some("phone".to_owned()),
            credential_id: Some("0123abcd".to_owned()),
            auth_route: "bearer-quic".to_owned(),
            peer_uid: None,
            serving_user: ServingUser {
                uid: 501,
                name: Some("me".to_owned()),
            },
            host: "mini".to_owned(),
            server_version: "0.30.0".to_owned(),
            ssh_client: None,
        }
    }

    #[test]
    fn prose_prints_one_labelled_field_per_line() {
        assert_eq!(
            prose_lines(&bearer_record(), &OwnPane::None),
            [
                "Principal:       phone",
                "Credential ID:   0123abcd",
                "Auth route:      bearer-quic",
                "SSH client:      none",
                "Peer UID:        none",
                "Serving user:    me (uid 501)",
                "Host:            mini",
                "Server version:  0.30.0",
                "Pane:            none",
            ]
        );
    }

    #[test]
    fn prose_names_the_ssh_client_of_an_ssh_stdio_route() {
        let mut record = bearer_record();
        record.auth_route = "ssh-stdio".to_owned();
        record.ssh_client = Some(phux_protocol::wire::frame::SshClient {
            addr: "2001:db8::1".to_owned(),
            port: 40000,
        });
        assert_eq!(
            prose_lines(&record, &OwnPane::None)[3],
            "SSH client:      2001:db8::1 port 40000"
        );
    }

    #[test]
    fn prose_names_absent_fields_and_a_nameless_uid() {
        let mut record = bearer_record();
        record.principal = None;
        record.credential_id = None;
        record.auth_route = "uds".to_owned();
        record.peer_uid = Some(501);
        record.serving_user.name = None;
        let lines = prose_lines(&record, &OwnPane::None);
        assert_eq!(lines[0], "Principal:       none");
        assert_eq!(lines[4], "Peer UID:        501");
        assert_eq!(lines[5], "Serving user:    uid 501");
    }

    #[test]
    fn the_pane_is_named_only_when_confirmed_and_a_doubt_is_explained() {
        let raw = || serde_json::json!({"schema_version": 1});
        let doc = with_pane(raw(), &OwnPane::Confirmed(5));
        assert_eq!(doc["pane"], "@5");
        assert!(doc["pane_problem"].is_null(), "{doc}");
        for (certainty, says, silent, shown) in [
            (Certainty::Disproved, "pane_problem", "pane_doubt", "none"),
            (Certainty::Hidden, "pane_doubt", "pane_problem", "@5"),
        ] {
            let own = OwnPane::Doubted(Doubt {
                claimed: "@5".to_owned(),
                id: Some(5),
                certainty,
                reason: "it left".to_owned(),
                hook: false,
            });
            let doc = with_pane(raw(), &own);
            assert!(doc["pane"].is_null() && doc[silent].is_null(), "{doc}");
            let why = doc[says].as_str().unwrap_or_default();
            assert!(why.contains("@5") && why.contains("it left"), "{doc}");
            assert_eq!(pane_line(&own), format!("{shown} ({why})"));
        }
    }
}

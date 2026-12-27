use std::path::Path;

use phux_client::attach::AttachError;

use crate::commands::diagnostics::no_server_lines;
use crate::commands::sh_quote;

/// Every word is quoted, and an embedded single quote is escaped rather
/// than terminating the quoting.
#[test]
fn sh_quote_is_unconditional_and_closes_over_single_quotes() {
    assert_eq!(sh_quote("claude"), "'claude'");
    assert_eq!(sh_quote("/opt/my agent/claude"), "'/opt/my agent/claude'");
    assert_eq!(sh_quote("it's"), r"'it'\''s'");
    assert_eq!(sh_quote(""), "''");
    // The injection this exists to stop: nothing escapes the quotes.
    assert_eq!(sh_quote("; rm -rf /"), "'; rm -rf /'");
    assert_eq!(sh_quote("$(whoami)"), "'$(whoami)'");
}

fn refused_io() -> AttachError {
    AttachError::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused))
}

#[test]
fn agent_resolve_exit_matches_the_refusal_unless_status_is_kept() {
    use phux_client::selector::AgentResolveError;
    let t = phux_protocol::ids::ResourceId::local(1);
    for err in [
        AgentResolveError::Unknown { name: "a".into() },
        AgentResolveError::Ambiguous {
            name: "a".into(),
            candidates: vec![],
        },
        AgentResolveError::AmbiguousSession {
            name: "a".into(),
            terminal: t.clone(),
            candidates: vec![],
        },
        AgentResolveError::Withdrawn {
            name: "a".into(),
            terminal: t,
        },
        AgentResolveError::PartialIndex {
            name: "a".into(),
            matched: vec![],
        },
    ] {
        assert_eq!(
            super::targets::agent_resolve_exit(&err, false),
            err.exit_code()
        );
    }
    let partial = AgentResolveError::PartialIndex {
        name: "a".into(),
        matched: vec![],
    };
    assert_eq!(super::targets::agent_resolve_exit(&partial, false), 3);
    assert_eq!(super::targets::agent_resolve_exit(&partial, true), 1);
}

const SERVER_LOG: &str = "server log: /state/phux/server.log";
const DOCTOR: &str = "run `phux doctor` for a health check";

#[test]
fn no_server_lines_name_their_cause_log_and_doctor() {
    let socket = Path::new("/tmp/phux-test.sock");
    let log = Path::new("/state/phux/server.log");
    let lines = |err: &AttachError, verb| no_server_lines(err, socket, verb, log, None);
    assert_eq!(
        lines(&refused_io(), "ls"),
        [
            "no server running at /tmp/phux-test.sock",
            "start one with `phux` (attaches, auto-starting a server) or `phux server --ensure`",
            SERVER_LOG,
            DOCTOR,
        ]
    );
    assert_eq!(
        lines(&AttachError::Disconnected, "kill"),
        [
            "server closed the connection during kill",
            SERVER_LOG,
            DOCTOR
        ]
    );
    assert_eq!(
        lines(&AttachError::Refused("policy said no".to_owned()), "tag"),
        [
            "tag failed: server refused the request: policy said no",
            SERVER_LOG,
            DOCTOR
        ]
    );
}

/// A socket that exists but cannot be dialed names the path and the OS
/// reason, not the client's internal "attach loop io error" wording.
#[test]
fn no_server_unreachable_socket_names_the_path_and_reason() {
    let denied = AttachError::Io(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    let socket = Path::new("/tmp/s.sock");
    let lines = no_server_lines(&denied, socket, "ls", Path::new("/log"), None);
    assert!(
        lines[0].starts_with("ls: cannot reach the server socket /tmp/s.sock: "),
        "{lines:?}"
    );
    assert!(!lines[0].contains("attach loop"), "{lines:?}");
    assert_eq!(lines[2], DOCTOR);

    let json = super::json_err::no_server_error(&denied, socket, "ls");
    assert_eq!(json.code, super::json_err::codes::TRANSPORT);
    assert!(json.message.contains("/tmp/s.sock"), "{}", json.message);
}

/// What a 2.0 server answers this build, word for word, and what a 0.9 one did.
fn version_refusals() -> [String; 2] {
    let version = phux_protocol::PROTOCOL_VERSION;
    let offered = format!(
        "incompatible protocol: client offered {}.{}.{}, server requires",
        version.major, version.minor, version.patch,
    );
    [
        format!(
            "{offered} 2.x; update phux there; a program started before an update keeps the old \
             version until it is started again"
        ),
        format!("{offered} 0.9.x; update the phux server so protocol major.minor match"),
    ]
}

/// The advice for the refusal `message`: the older side by name, and nothing
/// that would end what runs in the server.
fn assert_names_the_older_side(text: &str, message: &str) {
    let says = if message.contains("requires 2.x") {
        ["this phux is older than the server", "`phux update`"]
    } else {
        ["is older than this phux", "finish there first"]
    };
    for part in says {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(text.contains("keeps running"), "{text}");
    for forbidden in [
        "kill",
        "stop",
        "stale",
        "remove",
        "lsof",
        "run `phux doctor`",
    ] {
        assert!(!text.contains(forbidden), "{forbidden} in {text}");
    }
}

/// A live server of another version is explained by which side to update.
#[test]
fn a_server_of_another_version_is_never_called_stale_or_to_be_stopped() {
    let socket = Path::new("/tmp/other.sock");
    let log = Path::new("/state/phux/server.log");
    for message in version_refusals() {
        let err = AttachError::IncompatibleProtocol(message.clone());
        for pid in [Some(4242), None] {
            let lines = no_server_lines(&err, socket, "ls", log, pid);
            assert_names_the_older_side(&lines.join("\n"), &message);
        }
    }
}

/// A selector that names nothing is told in the words of 2.0.
#[test]
fn a_wrong_selector_is_told_how_one_is_written() {
    let refusal = crate::commands::targets::parse_target(Some("=")).unwrap_err();
    assert_eq!(refusal.err.code, "invalid_selector");
    assert!(refusal.err.remedy.contains("NAME:TAB.PANE"), "{refusal:?}");
    assert!(!refusal.err.remedy.contains("WIN"), "{refusal:?}");
}

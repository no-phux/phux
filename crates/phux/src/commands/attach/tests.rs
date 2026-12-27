//! Attach lookup and transport-shape contracts.

use phux_client::attach::{AttachError, Dial};
use phux_dial::{CertTrust, QuicDial, WsDial};

use super::native::{OVERLAY_REACHABILITY_HINT, reachability_hint};
use super::remote::remote_repair;
use super::*;

mod broken_link;

/// Only a pane attaching to its own server is refused, and the override
/// or a different socket lets it through.
#[test]
fn nested_attach_is_refused_only_against_the_panes_own_server() {
    let own = Path::new("/tmp/phux-nested-test/phux.sock");
    let other = Path::new("/tmp/phux-nested-test/other.sock");
    assert!(is_nested_attach(own, true, Some(own), false));
    assert!(!is_nested_attach(own, true, Some(own), true), "override");
    assert!(
        !is_nested_attach(other, true, Some(own), false),
        "other server"
    );
    assert!(
        !is_nested_attach(own, false, Some(own), false),
        "not in a pane"
    );
    assert!(!is_nested_attach(own, true, None, false), "no pane socket");
}

/// `phux attach X` against a live server that has no `X` used to print
/// only the server's refusal. Attach stays lookup-only (tmux's `attach -t`
/// refuses the same way), so the miss names the verb that creates it.
#[test]
fn a_missing_session_names_the_create_and_list_verbs() {
    let session = |name: &str| {
        phux_protocol::wire::info::SessionInfo::new(phux_protocol::ids::SessionId::new(1), name)
    };
    let snapshot = phux_protocol::wire::info::SessionSnapshot::new(
        phux_protocol::ids::SessionId::new(1),
        phux_protocol::ids::WindowId::new(1),
        phux_protocol::ids::ResourceId::local(1),
    )
    .with_sessions(vec![session("main")]);
    assert!(session_is_missing(&snapshot, "work"));
    assert!(!session_is_missing(&snapshot, "main"));

    assert_eq!(
        missing_session_lines(&snapshot, "work"),
        vec![
            "no session named 'work' on this server".to_owned(),
            "create it with `phux new work`, or run `phux ls` to list sessions".to_owned(),
        ]
    );
    assert!(missing_session_lines(&snapshot, "man")[0].ends_with("; nearest: main"));
    assert!(missing_session_lines(&snapshot, "my work")[1].contains("`phux new 'my work'`"));
}

/// The overlay hint fires only for a reachability failure on a
/// non-loopback target — never for pin/auth failures (a host that
/// answered) and never for loopback (no overlay involved).
#[test]
fn reachability_hint_gates_on_variant_and_loopback() {
    let unreachable = AttachError::Unreachable("x".to_owned());
    assert_eq!(
        reachability_hint(&unreachable, false),
        Some(OVERLAY_REACHABILITY_HINT)
    );
    assert_eq!(reachability_hint(&unreachable, true), None);

    let pin_mismatch = AttachError::Connect(
        "server certificate fingerprint mismatch (pinned AA, got BB)".to_owned(),
    );
    assert_eq!(reachability_hint(&pin_mismatch, false), None);

    let io = AttachError::Io(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
    assert_eq!(reachability_hint(&io, false), None);
}

#[test]
fn remote_repair_is_limited_to_early_transport_failures() {
    // A refused credential means a host answered: only a re-pair helps.
    // Nobody answering means the server is most likely stopped.
    for (result, repair) in [
        (
            Err(AttachError::Connect("bad credential".to_owned())),
            Repair::RePair,
        ),
        (
            Err(AttachError::Unreachable("no route".to_owned())),
            Repair::Start,
        ),
        (
            Err(AttachError::Refused("no such session".to_owned())),
            Repair::None,
        ),
        (Err(AttachError::Disconnected), Repair::None),
        (Ok(()), Repair::None),
    ] {
        assert_eq!(remote_repair(&result), repair);
    }
}

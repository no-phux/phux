//! Attach lookup and transport-shape contracts.

use phux_client::attach::{AttachError, Dial};
use phux_dial::{CertTrust, QuicDial, WsDial};

use super::native::{OVERLAY_REACHABILITY_HINT, reachability_hint};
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

//! Attach lookup and transport-shape contracts.

use phux_client::attach::{AttachError, Dial};
use phux_dial::{CertTrust, QuicDial, WsDial};

use super::native::{OVERLAY_REACHABILITY_HINT, reachability_hint};
use super::*;

mod broken_link;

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

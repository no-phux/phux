//! Link rendering: secrets stay out of the query, and the QR fits.

use super::link::{ServerPins, build_connect_link, build_connect_link_pinned};
use super::parse_connect_link;

/// The secrets ride the fragment, which a browser never sends (#2396).
#[test]
fn link_secrets_stay_out_of_the_query() {
    let link = build_connect_link_pinned(
        "wss://h:1",
        Some("quic://h:2"),
        None,
        ServerPins {
            leaf: Some("AB"),
            authority: None,
            enrollment: Some("ticket"),
        },
        "deadbeef",
    );
    assert_eq!(
        link,
        "https://phux.sh/connect?url=wss://h:1&quic=quic://h:2&fp=AB#enroll=ticket&token=deadbeef"
    );
    let (query, _) = link.split_once('#').expect("a fragment");
    assert!(!query.contains("ticket") && !query.contains("deadbeef"));
    let parsed = parse_connect_link(&link).expect("parse");
    assert_eq!(parsed.enrollment_ticket.as_deref(), Some("ticket"));
    assert_eq!(parsed.token, "deadbeef");
}

#[test]
fn a_larger_qr_is_wider_and_the_scale_stays_inside_the_terminal() {
    let link = build_connect_link(
        "wss://100.64.0.2:8787",
        None,
        Some("studio"),
        Some("AB:CD"),
        &"ab".repeat(32),
    );
    let small = super::qr::render_qr_scaled(&link, 1).expect("scale 1");
    let large = super::qr::render_qr_scaled(&link, 2).expect("scale 2");
    let width = super::qr::art_width;
    assert_eq!(width(&large), width(&small) * 2);
    let columns = u16::try_from(width(&small)).unwrap();
    assert_eq!(super::qr::qr_scale_that_fits(&link, columns), 1);
    assert_eq!(
        super::qr::qr_scale_that_fits(&link, columns.saturating_mul(2)),
        2
    );
}

/// A single-use link says when it lapses and that pairing keeps it (#2398);
/// `--reusable` still says it never expires.
#[test]
fn the_expiry_line_states_a_single_use_deadline_plainly() {
    let deadline = jiff::Timestamp::from_second(1_800_000_000).ok().unwrap();
    let mut secret = super::card::HumanSecret {
        credential_id: "cred",
        token: "ab",
        fingerprint: None,
        link: Some("https://phux.sh/connect?url=wss://h:1#token=ab"),
        host_name: "mini",
        ticket: None,
        pins: Vec::new(),
        expires_at: None,
        expires_label: None,
        first_use_by: Some(deadline),
        qr: false,
        default_qr: false,
        secret_file: None,
        surface: super::present::SecretSurface::Text,
        hide_bearer: false,
        after: super::card::AfterMint::Exit,
        guest: None,
    };
    let line = super::card::expiry_text(&secret);
    assert!(
        line.starts_with("2027-01-15T08:00:00Z (10 minutes) unless a device pairs first"),
        "{line}"
    );
    assert!(line.ends_with("SINGLE USE"), "{line}");
    let body = super::card::secret_file_body(&secret);
    assert!(
        body.contains("link_expires_at=2027-01-15T08:00:00Z\n"),
        "{body}"
    );
    secret.first_use_by = None;
    assert!(super::card::expiry_text(&secret).starts_with("NEVER"));
}

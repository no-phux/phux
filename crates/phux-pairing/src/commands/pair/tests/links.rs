use super::super::link::{
    ServerPins, build_connect_link, build_connect_link_pinned, build_relay_connect_link,
    legacy_connect_link,
};
use super::super::{parse_connect_link, percent_encode};

#[test]
fn link_includes_only_present_fields_in_stable_order() {
    // url + token are the floor.
    assert_eq!(
        build_connect_link("wss://h:1", None, None, None, "deadbeef"),
        "https://phux.sh/connect?url=wss://h:1#token=deadbeef"
    );
    // Full house, in the order the mobile parser documents.
    assert_eq!(
        build_connect_link(
            "wss://10.0.0.2:8787",
            Some("quic://10.0.0.2:8788"),
            Some("mini"),
            Some("AB:CD"),
            "deadbeef"
        ),
        "https://phux.sh/connect?url=wss://10.0.0.2:8787&quic=quic://10.0.0.2:8788&name=mini&fp=AB:CD#token=deadbeef"
    );
    // No fingerprint — the fp param is absent, not empty.
    assert_eq!(
        build_connect_link("wss://h:1", None, Some("mini"), None, "deadbeef"),
        "https://phux.sh/connect?url=wss://h:1&name=mini#token=deadbeef"
    );
}

#[test]
fn name_is_percent_encoded() {
    assert_eq!(percent_encode("studio mini"), "studio%20mini");
    assert_eq!(percent_encode("plain-name_1.ok~"), "plain-name_1.ok~");
    assert_eq!(percent_encode("a&b=c"), "a%26b%3Dc");
    assert_eq!(
        build_connect_link("wss://h:1", None, Some("studio mini"), None, "aa"),
        "https://phux.sh/connect?url=wss://h:1&name=studio%20mini#token=aa"
    );
}

/// The parser is the builder's exact inverse; the shape is a cross-repo
/// contract.
#[test]
fn connect_link_round_trips() {
    let link = build_connect_link(
        "wss://100.64.0.2:8787",
        Some("quic://100.64.0.2:8788"),
        Some("mini box"),
        Some("AB:CD:EF"),
        "deadbeef",
    );
    let parsed = parse_connect_link(&link).expect("parse");
    assert_eq!(parsed.url.as_deref(), Some("wss://100.64.0.2:8787"));
    assert_eq!(parsed.tls_server_name, None);
    assert_eq!(parsed.quic.as_deref(), Some("quic://100.64.0.2:8788"));
    assert_eq!(parsed.name.as_deref(), Some("mini box"));
    assert_eq!(parsed.cert_fingerprint.as_deref(), Some("AB:CD:EF"));
    assert_eq!(parsed.token, "deadbeef");
}

/// ADR-0153: a direct link carries the server's CA as `ca` after `fp`,
/// in its canonical spelling; a malformed one refuses the link rather
/// than pinning nothing silently, and a link without one parses as
/// before.
#[test]
fn a_link_carries_the_certificate_authority_after_the_leaf_pin() {
    let authority = format!("sha256:{}", "ab".repeat(32));
    let link = build_connect_link_pinned(
        "wss://100.64.0.2:8787",
        None,
        None,
        ServerPins {
            leaf: Some("AB:CD"),
            authority: Some(&authority),
            enrollment: None,
        },
        "deadbeef",
    );
    assert_eq!(
        link,
        format!(
            "https://phux.sh/connect?url=wss://100.64.0.2:8787&fp=AB:CD&ca={authority}#token=deadbeef"
        )
    );
    let parsed = parse_connect_link(&link).expect("parse");
    assert_eq!(parsed.ca_fingerprint.as_deref(), Some(authority.as_str()));
    assert_eq!(parsed.cert_fingerprint.as_deref(), Some("AB:CD"));

    let shouted = link.replace(
        &authority,
        &authority.to_uppercase().replace("SHA256", "sha256"),
    );
    assert_eq!(
        parse_connect_link(&shouted)
            .expect("any hex case")
            .ca_fingerprint
            .as_deref(),
        Some(authority.as_str())
    );
    let truncated = link.replace(&authority, "sha256:abcd");
    let err = parse_connect_link(&truncated).expect_err("a truncated pin");
    assert!(err.contains("ca"), "{err}");
    assert_eq!(
        parse_connect_link(&build_connect_link(
            "wss://h:1",
            None,
            None,
            Some("AB"),
            "t"
        ))
        .expect("parse")
        .ca_fingerprint,
        None
    );
}

#[test]
fn legacy_scheme_is_the_same_link_under_another_prefix() {
    let link = build_connect_link(
        "wss://mini:8787",
        None,
        Some("studio mini"),
        Some("AB:CD"),
        "tok",
    );
    let legacy = legacy_connect_link(&link).expect("built links always respell");
    assert_eq!(
        legacy,
        "phux://connect?url=wss://mini:8787&name=studio%20mini&fp=AB:CD#token=tok"
    );
    assert_eq!(
        parse_connect_link(&legacy).expect("legacy parse"),
        parse_connect_link(&link).expect("https parse"),
    );
    // Only an https connect link has a legacy spelling.
    assert_eq!(
        legacy_connect_link("phux://connect?url=wss://x&token=t"),
        None
    );
    assert_eq!(legacy_connect_link("https://example.com/connect?x=1"), None);
}

/// The two fields a dial cannot proceed without are rejected loudly,
/// and a non-ws scheme is refused rather than dialed.
#[test]
fn connect_link_refuses_links_that_cannot_dial() {
    // Not a connect link at all: a different host, or a different path
    // under the right host.
    assert!(parse_connect_link("https://example.com").is_err());
    assert!(parse_connect_link("https://example.com/connect?url=wss://m:1&token=t").is_err());
    assert!(parse_connect_link("https://phux.phall.io/other?url=wss://m:1&token=t").is_err());
    assert!(parse_connect_link("https://phux.sh/connected?url=wss://m:1&token=t").is_err());
    // No token: grants no access.
    assert!(parse_connect_link("https://phux.sh/connect?url=wss://mini:8787").is_err());
    // No url: names no server.
    assert!(parse_connect_link("https://phux.sh/connect?token=tok").is_err());
    // `url` stays the WebSocket fallback; QUIC has its own additive key.
    assert!(parse_connect_link("https://phux.sh/connect?url=quic://mini:8788&token=tok").is_err());
    for invalid_quic in [
        "https://mini:8788",
        "quic://mini",
        "quic://mini:0",
        "quic://mini:not-a-port",
        "quic://user@mini:8788",
        "quic://mini:8788/path",
        "quic://mini:8788?mode=fast",
        "quic://fd7a:115c:a1e0::1:8788",
    ] {
        assert!(
            parse_connect_link(&format!(
                "https://phux.sh/connect?url=wss://mini:8787&quic={invalid_quic}&token=tok"
            ))
            .is_err(),
            "accepted {invalid_quic}"
        );
    }
    // Empty values are the same as absent, under either prefix.
    assert!(parse_connect_link("https://phux.sh/connect?url=wss://mini:8787&token=").is_err());
    assert!(parse_connect_link("phux://connect?url=wss://mini:8787&token=").is_err());
    // Ambiguous endpoint and credential fields fail closed.
    for duplicate in [
        "url=wss://one:8787&url=wss://two:8787&token=tok",
        "url=wss://mini:8787&quic=quic://one:8788&quic=quic://two:8788&token=tok",
        "url=wss://mini:8787&token=one&token=two",
    ] {
        assert!(
            parse_connect_link(&format!("https://phux.sh/connect?{duplicate}")).is_err(),
            "accepted {duplicate}"
        );
    }
}

#[test]
fn relay_link_round_trips_without_a_url() {
    let link = build_relay_connect_link(
        "relay.example:4433",
        "mini-route",
        Some("mini box"),
        ServerPins {
            leaf: Some("AB:CD"),
            ..ServerPins::default()
        },
        "deadbeef",
    );
    assert_eq!(
        link,
        "https://phux.sh/connect?quic=quic://relay.example:4433&sni=mini-route\
         &name=mini%20box&fp=AB:CD#token=deadbeef"
    );
    let parsed = parse_connect_link(&link).expect("parse");
    assert_eq!(parsed.url, None);
    assert_eq!(parsed.quic.as_deref(), Some("quic://relay.example:4433"));
    assert_eq!(parsed.tls_server_name.as_deref(), Some("mini-route"));
    assert_eq!(parsed.name.as_deref(), Some("mini box"));
    assert_eq!(parsed.cert_fingerprint.as_deref(), Some("AB:CD"));
    assert_eq!(parsed.token, "deadbeef");
    assert_eq!(
        parsed.registry_endpoint(),
        Some("quic://relay.example:4433")
    );
    let legacy = legacy_connect_link(&link).expect("respells");
    assert_eq!(parse_connect_link(&legacy).expect("legacy parse"), parsed);
}

//! Hub table and runtime tests.
use super::*;

fn entry(name: &str, endpoint: &str, enabled: bool) -> SatelliteConfigEntry {
    SatelliteConfigEntry {
        name: name.to_owned(),
        endpoint: endpoint.to_owned(),
        enabled,
        token_file: None,
        cert_fingerprint: None,
        client_cert: None,
        client_key: None,
        color: None,
        link: None,
    }
}

#[test]
fn parses_quic_ws_and_inbound_endpoints_and_displays_them_back() {
    let quic = |host: &str| SatelliteTarget::Quic {
        host: host.to_owned(),
        port: 8788,
    };
    let url = |url: &str| url.to_owned();
    assert_eq!(parse_endpoint("quic://devbox:8788"), Ok(quic("devbox")));
    assert_eq!(parse_endpoint("quic://[::1]:8788"), Ok(quic("[::1]")));
    let ws = "ws://127.0.0.1:8787";
    assert_eq!(parse_endpoint(ws), Ok(SatelliteTarget::Ws { url: url(ws) }));
    let wss = "wss://host:8787/phux";
    assert_eq!(
        parse_endpoint(wss),
        Ok(SatelliteTarget::Wss { url: url(wss) })
    );
    // `inbound://` is exactly the bare scheme.
    assert_eq!(parse_endpoint("inbound://"), Ok(SatelliteTarget::Inbound));
    for endpoint in ["inbound://host", "inbound:", "inbound://:1"] {
        assert!(parse_endpoint(endpoint).is_err(), "{endpoint}");
    }
    for endpoint in [
        "quic://devbox:8788",
        "ssh://devbox",
        "ssh://me@devbox:2222",
        "ssh://[::1]:2222",
        "inbound://",
    ] {
        let shown = parse_endpoint(endpoint).unwrap().to_string();
        assert_eq!(shown, endpoint);
    }
}

#[test]
fn parses_ssh_host_user_port_matrix() {
    let cases: &[(&str, Option<&str>, &str, Option<u16>)] = &[
        ("ssh://devbox", None, "devbox", None),
        ("ssh://devbox.example.com", None, "devbox.example.com", None),
        ("ssh://devbox:2222", None, "devbox", Some(2222)),
        ("ssh://me@devbox", Some("me"), "devbox", None),
        ("ssh://me@devbox:2222", Some("me"), "devbox", Some(2222)),
        (
            "ssh://build-agent@10.0.0.7:22",
            Some("build-agent"),
            "10.0.0.7",
            Some(22),
        ),
        ("ssh://[::1]", None, "::1", None),
        ("ssh://[::1]:2222", None, "::1", Some(2222)),
        (
            "ssh://me@[2001:db8::1]:2222",
            Some("me"),
            "2001:db8::1",
            Some(2222),
        ),
    ];
    for (endpoint, user, host, port) in cases {
        assert_eq!(
            parse_endpoint(endpoint),
            Ok(SatelliteTarget::Ssh {
                user: user.map(str::to_owned),
                host: (*host).to_owned(),
                port: *port,
            }),
            "{endpoint}"
        );
    }
}

#[test]
fn rejects_malformed_endpoints() {
    // (endpoint, expected reason fragment; "" = any error)
    let cases: &[(&str, &str)] = &[
        ("devbox:8788", "missing '<scheme>://'"),
        ("://devbox", "empty scheme"),
        ("http://devbox", "unsupported scheme 'http'"),
        ("quic://", ""),
        ("quic://:8788", ""),
        ("ws:///path", ""),
        ("wss://", ""),
        ("quic://devbox", "explicit port"),
        ("quic://devbox:phux", ""),
        ("quic://devbox:0", ""),
        ("quic://devbox:70000", ""),
        ("quic://devbox:8788/route", "no path"),
        ("ssh://devbox/path", "no path"),
        ("ssh://@devbox", "empty user"),
        ("ssh://me@", "empty host"),
        ("ssh://devbox:", "not a valid port"),
        ("ssh://devbox:0", "non-zero"),
        ("ssh://devbox:70000", "not a valid port"),
        ("ssh://devbox:ssh", "not a valid port"),
        ("ssh://[::1", "unclosed"),
        ("ssh://[]", "empty host"),
        ("ssh://[::1]junk", "trailing garbage"),
        // Unbracketed IPv6 is ambiguous with `host:port`.
        ("ssh://::1", "invalid character"),
        // Option injection and shell metacharacters never reach argv.
        ("ssh://-oProxyCommand=evil", "must not start with '-'"),
        ("ssh://-fool@devbox", "must not start with '-'"),
        ("ssh://dev box", "invalid character"),
        ("ssh://devbox;rm", "invalid character"),
        ("ssh://me$@devbox", "invalid character"),
        ("ssh://dev`box`", "invalid character"),
    ];
    for (endpoint, fragment) in cases {
        let err = parse_endpoint(endpoint).unwrap_err();
        assert!(err.contains(fragment), "{endpoint}: {err}");
    }
}

// --- table construction ------------------------------------------

#[test]
fn duplicate_names_rejected_even_when_one_is_disabled() {
    for first_enabled in [true, false] {
        let err = HubTable::from_registry(&[
            entry("devbox", "quic://a:1", first_enabled),
            entry("devbox", "quic://b:2", true),
        ])
        .unwrap_err();
        assert_eq!(
            err,
            HubTableError::DuplicateName {
                name: "devbox".to_owned(),
            }
        );
    }
}

#[test]
fn half_a_client_identity_is_refused_by_name() {
    let mut half = entry("devbox", "quic://devbox:8788", true);
    half.client_cert = Some(PathBuf::from("/state/devbox.pem"));
    let err = HubTable::from_registry(&[half]).unwrap_err();
    assert!(
        matches!(&err, HubTableError::ClientIdentity { name, .. } if name == "devbox"),
        "{err:?}"
    );
}

#[test]
fn malformed_enabled_entry_fails_with_name_and_endpoint() {
    let err = HubTable::from_registry(&[entry("devbox", "gopher://devbox", true)]).unwrap_err();
    match err {
        HubTableError::MalformedEndpoint {
            name,
            endpoint,
            reason,
        } => {
            assert_eq!(name, "devbox");
            assert_eq!(endpoint, "gopher://devbox");
            assert!(reason.contains("unsupported scheme"), "{reason}");
        }
        other @ (HubTableError::DuplicateName { .. } | HubTableError::ClientIdentity { .. }) => {
            panic!("expected MalformedEndpoint, got {other:?}")
        }
    }
}

// --- hub gate ------------------------------------------------------

/// Its certificate has to be the one that is known, so without a pin nobody is
/// looked for there.
#[test]
fn beside_a_1x_server_is_two_ports_further_and_only_with_a_pin() -> Result<(), String> {
    let beside = |endpoint: &str, pin: Option<&str>| {
        let entry = HubEntry {
            target: parse_endpoint(endpoint)?,
            token_file: None,
            cert_fingerprint: pin.map(str::to_owned),
            client_identity: None,
        };
        let beside = entry.beside_old();
        let is_pinned = |one: &HubEntry| one.cert_fingerprint == entry.cert_fingerprint;
        assert!(beside.iter().all(is_pinned), "{beside:?}");
        Ok::<_, String>(beside.map(|one| one.target.to_string()))
    };
    for (there, further) in [
        ("quic://devbox:8788", "quic://devbox:8790"),
        ("quic://[fd7a::1]:8788", "quic://[fd7a::1]:8790"),
        ("wss://devbox:8787", "wss://devbox:8789"),
        ("wss://[fd7a::1]:8787/phux", "wss://[fd7a::1]:8789/phux"),
        ("wss://devbox:8787/a:8787", "wss://devbox:8789/a:8787"),
    ] {
        assert_eq!(beside(there, Some("ab"))?.as_deref(), Some(further));
        assert_eq!(beside(there, None)?, None, "{there}");
    }
    for nowhere in [
        "quic://devbox:65535",
        "wss://devbox/phux",
        "wss://[fd7a::1]",
        "ws://127.0.0.1:8787",
        "ssh://devbox",
        "inbound://",
    ] {
        assert_eq!(beside(nowhere, Some("ab"))?, None, "{nowhere}");
    }
    Ok(())
}

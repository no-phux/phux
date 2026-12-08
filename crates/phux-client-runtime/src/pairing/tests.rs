use super::*;

const DIRECT: &str =
    "https://phux.sh/connect?url=wss://mini:8787&quic=quic://mini:8788&token=legacy-token";

/// A link is recognized under every prefix, quoted or not, and an
/// error message never carries what follows `?` or `#`.
#[test]
fn connect_links_are_recognized_and_redacted() {
    for link in [
        DIRECT.to_owned(),
        format!("'{DIRECT}'"),
        DIRECT.replace(CONNECT_URI_PREFIX, LEGACY_CONNECT_URI_PREFIX),
        DIRECT.replace(CONNECT_URI_PREFIX, LEGACY_HOST_CONNECT_URI_PREFIX),
        "https://phux.sh/connect#token=t".to_owned(),
    ] {
        assert!(is_connect_link(&link), "{link}");
    }
    for other in [
        "quic://mini:8788",
        "https://phux.sh/connected?token=t",
        "https://example.com/connect?x=1",
        "mini",
    ] {
        assert!(!is_connect_link(other), "{other}");
    }
    let fragment = "https://phux.sh/connect?url=wss://m:1#enroll=ticket&token=secret";
    assert_eq!(redact_uri(fragment), "https://phux.sh/connect?\u{2026}");
    assert_eq!(redact_uri(DIRECT), "https://phux.sh/connect?\u{2026}");
    assert_eq!(redact_uri(" wss://m:1#token=x "), "wss://m:1#\u{2026}");
    assert_eq!(redact_uri("quic://mini:8788"), "quic://mini:8788");
}

#[test]
fn pairing_preserves_cli_endpoint_selection_and_legacy_credentials() {
    let direct = parse_connect_link(DIRECT).unwrap();
    assert_eq!(direct.token, "legacy-token");
    assert_eq!(direct.registry_endpoint(), Some("wss://mini:8787"));
    assert_eq!(direct.quic.as_deref(), Some("quic://mini:8788"));
    for prefix in [LEGACY_CONNECT_URI_PREFIX, LEGACY_HOST_CONNECT_URI_PREFIX] {
        assert_eq!(
            parse_connect_link(&DIRECT.replace(CONNECT_URI_PREFIX, prefix)).unwrap(),
            direct
        );
    }
    assert_eq!(
        parse_connect_link(&format!("  '{DIRECT}'\n")).unwrap(),
        direct
    );
    let relay =
        parse_connect_link("phux://connect?quic=quic://relay:4433&sni=mini-route&token=t").unwrap();
    assert_eq!(relay.registry_endpoint(), Some("quic://relay:4433"));
    assert_eq!(relay.tls_server_name.as_deref(), Some("mini-route"));
}

#[test]
fn pairing_accepts_direct_quic_without_inventing_a_websocket_fallback() {
    let direct =
        parse_connect_link("https://phux.sh/connect?quic=quic://mini:8788&token=t").unwrap();
    assert_eq!(direct.url, None);
    assert_eq!(direct.tls_server_name, None);
    assert_eq!(direct.registry_endpoint(), Some("quic://mini:8788"));
    for query in [
        "token=t",
        "url=&quic=&token=t",
        "quic=quic://mini:0&token=t",
        "quic=quic://user@mini:8788&token=t",
        "quic=ws://mini:8788&token=t",
        "url=wss://mini:8787&sni=route&token=t",
    ] {
        assert!(
            parse_connect_link(&format!("https://phux.sh/connect?{query}")).is_err(),
            "{query}"
        );
    }
}

#[test]
fn pairing_decodes_once_and_preserves_literal_plus() {
    let parsed = parse_connect_link(&format!(
        "{DIRECT}&name=mini+box%20%F0%9F%A6%80&future=%2520"
    ))
    .unwrap();
    assert_eq!(parsed.name.as_deref(), Some("mini+box 🦀"));
    assert_eq!(
        parse_connect_link(&DIRECT.replace("token=legacy-token", "t%6fken=a%2Bb+c"))
            .unwrap()
            .token,
        "a+b+c"
    );
}

#[test]
fn pairing_refuses_duplicates_even_with_escaped_keys() {
    for extra in [
        "token=other",
        "t%6fken=other",
        "url=wss://other:1",
        "name=a&name=b",
        "enroll=a&enroll=b",
        "future=a&future=b",
    ] {
        assert!(parse_connect_link(&format!("{DIRECT}&{extra}")).is_err());
    }
}

#[test]
fn pairing_checks_the_whole_outer_uri() {
    for prefix in [
        "https://phux.sh/connect/",
        "https://phux.sh/connect.evil",
        "https://phux.sh@evil/connect",
        "https://phux.sh:444/connect",
        "https://phux.sh/other/../connect",
        "phux://connect/",
        "phux-rune://connect",
    ] {
        assert!(parse_connect_link(&DIRECT.replace(CONNECT_URI_PREFIX, prefix)).is_err());
    }
    for suffix in [
        "#fragment",
        "#token=again",
        "#a=1#b=2",
        "\0",
        "&name=raw space",
        "&token=\nsecret",
    ] {
        assert!(parse_connect_link(&format!("{DIRECT}{suffix}")).is_err());
    }
}

#[test]
fn pairing_reads_secrets_from_the_fragment() {
    let query = "https://phux.sh/connect?url=wss://mini:8787&fp=AB&enroll=ticket&token=t";
    let fragment = "https://phux.sh/connect?url=wss://mini:8787&fp=AB#enroll=ticket&token=t";
    let parsed = parse_connect_link(fragment).unwrap();
    assert_eq!(parsed, parse_connect_link(query).unwrap());
    assert_eq!(parsed.token, "t");
    assert_eq!(parsed.enrollment_ticket.as_deref(), Some("ticket"));
    assert_eq!(
        parse_connect_link(&fragment.replace(CONNECT_URI_PREFIX, LEGACY_CONNECT_URI_PREFIX))
            .unwrap(),
        parsed
    );
    assert!(parse_connect_link("phux://connect#url=wss://mini:8787&token=t").is_err());
}

#[test]
fn pairing_refuses_malformed_escapes_controls_and_large_imports() {
    for value in [
        "%",
        "%0",
        "%GG",
        "%FF",
        "%00",
        "%0A",
        "%7f",
        "%C2%85",
        "raw\0",
        "raw\tvalue",
    ] {
        assert!(parse_connect_link(&format!("{DIRECT}&name={value}")).is_err());
        assert!(parse_connect_link(&format!("{DIRECT}&{value}=unknown")).is_err());
    }
    let at_limit = format!(
        "{DIRECT}&name={}",
        "a".repeat(MAX_CONNECT_LINK_BYTES - DIRECT.len() - 6)
    );
    assert!(parse_connect_link(&at_limit).is_ok());
    assert!(parse_connect_link(&(at_limit + "a")).is_err());
}

#[test]
fn pairing_errors_and_debug_never_echo_imported_secrets() {
    let secret = "unique-private-bearer";
    for field in [
        secret.to_owned(),
        format!("sni={secret}%20bad"),
        format!("quic={secret}"),
        format!("url={secret}"),
        format!("ca={secret}"),
        format!("name={secret}%GG"),
        format!("name={secret}%FF"),
    ] {
        let error =
            parse_connect_link(&format!("phux://connect?{field}&token={secret}")).unwrap_err();
        assert!(!error.contains(secret));
    }
    let debug = format!(
        "{:?}",
        parse_connect_link(&format!("{DIRECT}&name={secret}&enroll={secret}")).unwrap()
    );
    assert!(!debug.contains(secret));
    assert!(!debug.contains("legacy-token"));
}

#[test]
fn an_iroh_link_names_its_endpoint_and_requires_the_server_ca() {
    let id = "a1".repeat(32);
    let ca = format!("sha256:{}", "b2".repeat(32));
    let link = parse_connect_link(&format!(
        "https://phux.sh/connect?iroh={id}&name=mini&ca={ca}#enroll=t1&token=ab"
    ))
    .expect("an iroh link");
    let endpoint = format!("iroh://{id}");
    assert_eq!(link.iroh.as_deref(), Some(endpoint.as_str()));
    assert_eq!(link.registry_endpoint(), Some(endpoint.as_str()));
    assert_eq!(link.ca_fingerprint.as_deref(), Some(ca.as_str()));
    assert_eq!(link.quic, None);
    assert_eq!(link.url, None);

    let upper = format!("iroh://{}", id.to_uppercase());
    let spelled = parse_connect_link(&format!("phux://connect?iroh={upper}&ca={ca}&token=ab"))
        .expect("the scheme and case are normalized");
    assert_eq!(spelled.iroh.as_deref(), Some(endpoint.as_str()));

    for refused in [
        format!("phux://connect?iroh={id}&token=ab"),
        format!("phux://connect?iroh=short&ca={ca}&token=ab"),
        format!("phux://connect?iroh={id}&sni=route&quic=quic://r:1&ca={ca}&token=ab"),
        format!("phux://connect?iroh={id}&quic=quic://r:1&ca={ca}&token=ab"),
        format!("phux://connect?iroh={id}&url=wss://r:1&ca={ca}&token=ab"),
    ] {
        assert!(parse_connect_link(&refused).is_err(), "{refused}");
    }
}

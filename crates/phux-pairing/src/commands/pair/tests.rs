mod links;
mod refused;

use super::addresses::{
    PairAddresses, advertised_names, resolve_quic_endpoint, resolve_server_url,
};
use super::connector::select_relay_connector;
use super::link::build_connect_link;
use super::present::{LinkOutput, pair_document, phone_enrollment_requested, shows_default_qr};
use super::{LiveListeners, parse_connect_link};
use phux_config::overlay::MagicDns;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;

fn live(wss: Option<&str>, quic: Option<&str>) -> LiveListeners {
    LiveListeners::at(wss, quic)
}

fn addr(text: &str) -> Option<SocketAddr> {
    text.parse().ok()
}

/// `phux pair --json` pins `schema_version` 1 plus the documented
/// fields, with absent addresses/link reported as `null` rather than
/// omitted.
#[test]
fn pair_document_pins_the_contract_shape() {
    let overlay = [V4];
    let doc = pair_document(
        "deadbeef",
        Some("AB:CD"),
        &overlay,
        &live(Some("0.0.0.0:8787"), Some("0.0.0.0:8788")),
        Some("https://phux.sh/connect?url=wss://100.64.0.2:8787&token=deadbeef"),
        Path::new("/state/remote-tokens"),
        "credential-a",
        1,
        None,
    );
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["token"], "deadbeef");
    assert_eq!(doc["cert_fingerprint"], "AB:CD");
    assert_eq!(doc["overlay_addresses"], serde_json::json!(["100.64.0.2"]));
    assert_eq!(doc["ws_addr"], "0.0.0.0:8787");
    assert_eq!(doc["quic_addr"], "0.0.0.0:8788");
    assert_eq!(
        doc["connect_link"],
        "https://phux.sh/connect?url=wss://100.64.0.2:8787&token=deadbeef"
    );
    assert_eq!(doc["tokens_path"], "/state/remote-tokens");
    assert_eq!(doc["credential_id"], "credential-a");
    assert_eq!(doc["generation"], 1);
    assert!(doc["expires_at"].is_null());
    assert_eq!(doc.as_object().map(serde_json::Map::len), Some(11));

    // No listener of a transport bound: nulls, not absent keys.
    let doc = pair_document(
        "deadbeef",
        None,
        &[],
        &live(None, None),
        None,
        Path::new("/state/remote-tokens"),
        "credential-a",
        1,
        Some("2026-10-13T06:30:00Z"),
    );
    assert!(doc["cert_fingerprint"].is_null());
    assert!(doc["ws_addr"].is_null());
    assert!(doc["quic_addr"].is_null());
    assert!(doc["connect_link"].is_null());
    assert_eq!(doc["expires_at"], "2026-10-13T06:30:00Z");
    assert_eq!(doc["overlay_addresses"], serde_json::json!([]));
}

const V4: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 2));
const V6: IpAddr = IpAddr::V6(Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 1));

#[test]
fn host_flag_wins_and_gets_wss_scheme() -> Result<(), &'static str> {
    for (host, expected) in [
        // Bare host:port gets the wss:// the remote path always uses.
        ("100.64.0.2:8787", "wss://100.64.0.2:8787"),
        // A full URL passes through untouched (loopback dev path stays ws://).
        ("ws://127.0.0.1:8787", "ws://127.0.0.1:8787"),
        (
            "wss://mini.tail-net.ts.net:8787",
            "wss://mini.tail-net.ts.net:8787",
        ),
    ] {
        assert_eq!(
            resolve_server_url(Some(&host.parse()?), &[], None, None).as_deref(),
            Some(expected)
        );
    }
    // The flag also beats the bound listener and a detected overlay address.
    let host = "mini:1".parse()?;
    assert_eq!(
        resolve_server_url(Some(&host), &[V4], None, addr("100.64.0.2:2")).as_deref(),
        Some("wss://mini:1")
    );
    Ok(())
}

/// Without `--host`, the wss URL and the QUIC endpoint name the live bind
/// as a device dials it: concrete addresses keep their port, a wildcard
/// bind uses an overlay address of the same family, loopback is never
/// advertised, and IPv6 is bracketed.
#[test]
fn derived_endpoints_are_the_live_device_dialable_binds() {
    let v4: &[IpAddr] = &[V4];
    let v6: &[IpAddr] = &[V6];
    let mixed: &[IpAddr] = &[V4, V6];
    let v6_loopback: &[IpAddr] = &[IpAddr::V6(Ipv6Addr::LOCALHOST)];
    let none: &[IpAddr] = &[];
    for (overlay, bound, expected) in [
        (v4, Some("100.64.0.2:8787"), Some("100.64.0.2:8787")),
        (v4, Some("192.168.1.5:9000"), Some("192.168.1.5:9000")),
        (v4, Some("0.0.0.0:9001"), Some("100.64.0.2:9001")),
        (none, Some("0.0.0.0:9001"), None),
        (v6_loopback, Some("0.0.0.0:9001"), None),
        (v4, Some("127.0.0.1:8787"), None),
        (v4, None, None),
        (v6, Some("[::]:8787"), Some("[fd7a:115c:a1e0::1]:8787")),
        (mixed, Some("[::]:8788"), Some("[fd7a:115c:a1e0::1]:8788")),
    ] {
        let bound = bound.and_then(addr);
        let wss = resolve_server_url(None, overlay, None, bound);
        assert_eq!(wss, expected.map(|e| format!("wss://{e}")), "{bound:?}");
        let quic = resolve_quic_endpoint(overlay, None, bound);
        assert_eq!(quic, expected.map(|e| format!("quic://{e}")), "{bound:?}");
    }
}

fn magic_dns() -> MagicDns {
    MagicDns {
        name: "studio.tail9a8b.ts.net".to_owned(),
        addresses: vec![V4, V6],
    }
}

/// ADR-0164: an endpoint on an address the host's `MagicDNS` name stands
/// for is named by that name, on both the wss and quic legs, so the link
/// survives the tailnet reassigning the address. Any other address, and
/// `--host`, keep the address behaviour.
#[test]
fn magic_dns_names_the_tailnet_endpoints() -> Result<(), &'static str> {
    let magic = magic_dns();
    let wss = |host, overlay: &[IpAddr], bound| {
        resolve_server_url(host, overlay, Some(&magic), addr(bound))
    };
    let quic =
        |overlay: &[IpAddr], bound| resolve_quic_endpoint(overlay, Some(&magic), addr(bound));
    let name = "studio.tail9a8b.ts.net";
    assert_eq!(
        wss(None, &[V4], "100.64.0.2:8787"),
        Some(format!("wss://{name}:8787"))
    );
    assert_eq!(
        wss(None, &[V4], "0.0.0.0:9001"),
        Some(format!("wss://{name}:9001"))
    );
    assert_eq!(
        quic(&[V4], "100.64.0.2:8788"),
        Some(format!("quic://{name}:8788"))
    );
    // The name stands for the v6 tailnet address too, unbracketed.
    assert_eq!(
        quic(&[V6], "[::]:8788"),
        Some(format!("quic://{name}:8788"))
    );
    // A bind the name does not resolve to keeps its address.
    assert_eq!(
        wss(None, &[V4], "192.168.1.5:9000").as_deref(),
        Some("wss://192.168.1.5:9000")
    );
    assert_eq!(
        quic(&[], "100.64.0.9:8788").as_deref(),
        Some("quic://100.64.0.9:8788")
    );
    // Loopback and unresolvable wildcards are still not advertised.
    assert_eq!(quic(&[V4], "127.0.0.1:8788"), None);
    assert_eq!(quic(&[], "0.0.0.0:8788"), None);
    // `--host` is the operator's claim and wins over the name.
    let host = wss(Some(&"100.64.0.2:8787".parse()?), &[V4], "100.64.0.2:8787");
    assert_eq!(host.as_deref(), Some("wss://100.64.0.2:8787"));
    Ok(())
}

#[test]
fn a_magic_dns_link_round_trips_and_names_its_sans() {
    let magic = magic_dns();
    let v4 = [V4];
    let url = resolve_server_url(None, &v4, Some(&magic), addr("100.64.0.2:8787"));
    let quic = resolve_quic_endpoint(&v4, Some(&magic), addr("100.64.0.2:8788"));
    let link = build_connect_link(
        url.as_deref().expect("url"),
        quic.as_deref(),
        Some("studio"),
        Some("AB:CD"),
        "deadbeef",
    );
    assert_eq!(
        link,
        "https://phux.sh/connect?url=wss://studio.tail9a8b.ts.net:8787\
         &quic=quic://studio.tail9a8b.ts.net:8788&name=studio&fp=AB:CD#token=deadbeef"
    );
    let parsed = parse_connect_link(&link).expect("parse");
    assert_eq!(
        parsed.url.as_deref(),
        Some("wss://studio.tail9a8b.ts.net:8787")
    );
    assert_eq!(
        parsed.quic.as_deref(),
        Some("quic://studio.tail9a8b.ts.net:8788")
    );

    assert_eq!(
        advertised_names(url.as_deref(), quic.as_deref(), &v4),
        vec!["studio.tail9a8b.ts.net", "100.64.0.2"]
    );
    // A QUIC-only server still names its MagicDNS host in the SANs.
    assert_eq!(
        advertised_names(None, quic.as_deref(), &v4),
        vec!["studio.tail9a8b.ts.net", "100.64.0.2"]
    );
    assert_eq!(
        advertised_names(None, Some("quic://[fd7a:115c:a1e0::1]:8788"), &[]),
        vec!["fd7a:115c:a1e0::1"]
    );
}

/// The `MagicDNS` name is claimed by a fresh certificate but never warned
/// about on an existing one; every other advertised name still is.
#[test]
fn an_uncovered_magic_dns_name_is_not_warned_about() {
    let addresses = PairAddresses {
        overlay: vec![V4],
        live: live(Some("100.64.0.2:8787"), None),
        server_url: Some("wss://studio.tail9a8b.ts.net:8787".to_owned()),
        quic_endpoint: None,
        advertised: vec!["studio.tail9a8b.ts.net".to_owned(), "100.64.0.2".to_owned()],
        magic_dns_name: Some("studio.tail9a8b.ts.net".to_owned()),
    };
    assert_eq!(addresses.checked_names(), vec!["100.64.0.2"]);
    let without = PairAddresses {
        magic_dns_name: None,
        ..addresses
    };
    assert_eq!(without.checked_names(), without.advertised);
}

#[test]
fn machine_enrollment_accepts_loopback_but_phone_qrs_need_a_dialable_route() {
    let mut addresses = PairAddresses {
        overlay: vec![],
        live: live(None, Some("127.0.0.1:8788")),
        server_url: None,
        quic_endpoint: None,
        advertised: vec![],
        magic_dns_name: None,
    };
    assert!(addresses.enrollment_endpoint_ready(false));
    assert!(!addresses.enrollment_endpoint_ready(true));
    addresses.quic_endpoint = Some("quic://100.64.0.2:8788".to_owned());
    assert!(addresses.enrollment_endpoint_ready(true));
    addresses.live.quic = None;
    addresses.quic_endpoint = None;
    assert!(!addresses.enrollment_endpoint_ready(false));
    assert!(!addresses.enrollment_endpoint_ready(true));
}

/// The QR beneath the text link is the default only on a terminal, and
/// only when no other form was chosen: `--qr` (the camera form),
/// `--no-qr`, `--json`, or `--secret-file`.
#[test]
fn the_default_qr_shows_only_on_a_terminal_with_no_other_form() {
    assert!(shows_default_qr(false, true));
    assert!(!shows_default_qr(false, false), "piped output stays text");
    assert!(!shows_default_qr(true, true), "another form was chosen");
    assert!(!shows_default_qr(true, false));
}

/// Every printed link lets a phone enroll (#2397); `--json` only on
/// `--enroll`, and `--no-enroll` opts out of all of it.
#[test]
fn every_printed_link_enrolls_but_machine_mints_do_not() {
    for (enroll, qr, json, no_enroll, has_link, expected) in [
        (false, false, false, false, true, true),
        (false, true, false, false, false, true),
        (true, false, false, false, false, true),
        (false, false, false, false, false, false),
        (false, false, true, false, true, false),
        (true, false, true, false, true, true),
        (false, true, false, true, true, false),
        (false, false, false, true, true, false),
    ] {
        let output = LinkOutput {
            name: None,
            qr,
            default_qr: false,
            json,
            secret_file: None,
            expires_at: None,
            expires_label: None,
            first_use_by: None,
            no_enroll,
            confirm: false,
            guest: None,
        };
        assert_eq!(
            phone_enrollment_requested(enroll, output, has_link),
            expected,
            "enroll={enroll} qr={qr} json={json} no_enroll={no_enroll} link={has_link}"
        );
    }
}

/// The SAN list must be exactly what a client will ask for: the link's
/// host with no scheme, no port, and no v6 brackets.
#[test]
fn advertised_names_are_the_hosts_a_client_verifies() {
    let overlay = [V4];

    // The link host leads, and the overlay address it was derived from
    // does not repeat.
    assert_eq!(
        advertised_names(Some("wss://100.64.0.2:8787"), None, &overlay),
        vec!["100.64.0.2"]
    );

    // A `--host` name is carried alongside every detected overlay address:
    // `phux pair` prints them all as dialable, so all of them belong in
    // the certificate.
    assert_eq!(
        advertised_names(Some("wss://mini.tail-net.ts.net:8787"), None, &overlay),
        vec!["mini.tail-net.ts.net", "100.64.0.2"]
    );

    // v6 arrives bracketed in a URL and must be unbracketed in a SAN.
    let v6 = [IpAddr::V6(Ipv6Addr::LOCALHOST)];
    assert_eq!(
        advertised_names(Some("wss://[fd7a:115c:a1e0::1]:8787"), None, &v6),
        vec!["fd7a:115c:a1e0::1", "::1"]
    );

    // No link at all: still name whatever was detected, since the operator
    // may dial it by hand.
    assert_eq!(advertised_names(None, None, &overlay), vec!["100.64.0.2"]);
    assert!(advertised_names(None, None, &[]).is_empty());

    // A URL that will not parse contributes nothing rather than poisoning
    // the list — pairing still has a token to mint.
    assert_eq!(
        advertised_names(Some("not a url"), None, &overlay),
        ["100.64.0.2"]
    );
}

#[test]
fn camera_and_secret_file_output_omit_the_bearer() {
    use std::os::unix::fs::PermissionsExt;
    let token = "ab".repeat(32);
    let link = build_connect_link("wss://100.64.0.2:8787", None, None, None, &token);
    let secret = super::card::HumanSecret {
        credential_id: "credential-a",
        token: &token,
        fingerprint: Some("AB:CD"),
        link: Some(&link),
        host_name: "mini",
        ticket: None,
        pins: Vec::new(),
        expires_at: None,
        expires_label: None,
        first_use_by: None,
        qr: true,
        default_qr: false,
        secret_file: Some(Path::new("/tmp/pair-secret")),
        surface: super::present::SecretSurface::QrAndFile,
        hide_bearer: true,
        after: super::card::AfterMint::Exit,
        guest: None,
    };
    let body = super::card::secret_file_body(&secret);
    assert!(body.contains(&format!("token={token}")));
    assert!(body.contains(&format!("connect_link={link}")));
    assert!(body.contains("expires_at=never"));
    assert!(!super::present::hides_bearer(false, false, false));
    assert!(super::present::hides_bearer(true, false, false));
    assert!(super::present::hides_bearer(false, true, false));
    assert!(
        !super::present::hides_bearer(true, true, true),
        "json still carries the bearer"
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("secret");
    super::present::prepare_secret_file(&path).expect("new path");
    super::card::write_secret_file(&path, &secret).expect("write");
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert!(
        super::present::prepare_secret_file(&path).is_err(),
        "refuse to overwrite"
    );
    assert!("15m".parse::<super::Expiry>().is_ok());
    assert!("31d".parse::<super::Expiry>().is_err());
    assert!("0s".parse::<super::Expiry>().is_err());
}

fn connector(relay: &str) -> phux_config::ConnectorConfigEntry {
    phux_config::ConnectorConfigEntry {
        relay: relay.to_owned(),
        token_file: None,
        cert_fingerprint: Some("AB:CD".to_owned()),
    }
}

#[test]
fn relay_link_dials_a_configured_connector() {
    let one = vec![connector("relay.example:4433")];
    assert_eq!(
        select_relay_connector(one.clone(), None).expect("only one"),
        connector("relay.example:4433")
    );
    assert!(
        select_relay_connector(one, Some("other:4433"))
            .expect_err("unknown relay")
            .contains("relay.example:4433")
    );
    let none = select_relay_connector(Vec::new(), None).expect_err("none");
    assert!(none.contains("phux relay pair --route"), "{none}");
    let two = vec![connector("a:4433"), connector("b:4433")];
    let ambiguous = select_relay_connector(two.clone(), None).expect_err("ambiguous");
    assert!(ambiguous.contains("--relay HOST:PORT"), "{ambiguous}");
    assert_eq!(
        select_relay_connector(two, Some("b:4433")).expect("named"),
        connector("b:4433")
    );
}

#[test]
fn write_paired_mode_preserves_existing_keys_and_comments() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("config.toml");
    let original = "\
# header stays
[sidebar]
width = 30 # keep

[policy]
# chosen later
";
    std::fs::write(&config, original).expect("seed config");
    super::write_paired_mode(&config).expect("set paired");
    let written = std::fs::read_to_string(&config).expect("read config");
    assert!(written.contains("# header stays"), "{written}");
    assert!(written.contains("width = 30 # keep"), "{written}");
    assert!(written.contains("# chosen later"), "{written}");
    assert!(written.contains("mode = \"paired\""), "{written}");
    let loaded = phux_config::loader::load_from(&config).expect("loads");
    assert_eq!(loaded.policy.mode, Some(phux_config::PolicyMode::Paired));
    assert_eq!(loaded.sidebar.width, 30);

    let missing = dir.path().join("nested").join("config.toml");
    super::write_paired_mode(&missing).expect("create");
    let created = std::fs::read_to_string(&missing).expect("created");
    assert!(created.contains("[policy]"), "{created}");
    assert!(created.contains("mode = \"paired\""), "{created}");
    let loaded = phux_config::loader::load_from(&missing).expect("created loads");
    assert_eq!(loaded.policy.mode, Some(phux_config::PolicyMode::Paired));
}

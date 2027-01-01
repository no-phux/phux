use super::*;

fn value(gateway: &str) -> Vec<u8> {
    format!(r#"{{"gateway":"{gateway}","grant":"0123456789abcdef","host":"mini"}}"#).into_bytes()
}

#[test]
fn a_grant_is_bounded_and_its_gateway_is_https_or_loopback() {
    assert!(parse_grant(&value("https://push.example/v1/push")).is_ok());
    assert!(parse_grant(&value("http://127.0.0.1:8080/push")).is_ok());
    assert!(parse_grant(&value("http://[::1]:8080/push")).is_ok());
    assert!(parse_grant(&value("http://push.example/push")).is_err());
    assert!(parse_grant(&value("ftp://push.example")).is_err());
    assert!(parse_grant(&value("https://user@push.example")).is_err());
    assert!(parse_grant(&value(r"https://push.example/\r\nX: y")).is_err());
    assert!(parse_grant(br#"{"gateway":"https://x","grant":"short","host":"m"}"#).is_err());
    assert!(
        parse_grant(br#"{"gateway":"https://x","grant":"0123456789abcdef","host":""}"#).is_err()
    );
    assert!(parse_grant(b"not json").is_err());
    let said = parse_grant(br#"{"gateway":"https://x","grant":["secret"],"host":"m"}"#);
    assert!(said.is_err_and(|why| !why.contains("secret")));
    let said = parse_grant(b"\"secret\"");
    assert!(said.is_err_and(|why| !why.contains("secret")));
    let gateway = Gateway::parse("https://push.example/v1/push").expect("parses");
    assert_eq!((gateway.port, gateway.path.as_str()), (443, "/v1/push"));
}

/// A grant written before `finished` existed still parses, as off; the
/// flag turns it on; a field this server does not know is ignored.
#[test]
fn a_grant_opts_in_to_finished_and_an_older_grant_still_parses() {
    let old = parse_grant(&value("https://push.example/v1/push")).expect("old grant");
    assert!(!old.finished);
    let flagged = br#"{"gateway":"https://x","grant":"0123456789abcdef","host":"m","finished":true,"later":1}"#;
    assert!(parse_grant(flagged).expect("flagged grant").finished);
}

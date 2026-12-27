use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;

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
    assert!(parse_grant(br#"{"gateway":"https://x","grant":"short","host":"m"}"#).is_err());
    assert!(
        parse_grant(br#"{"gateway":"https://x","grant":"0123456789abcdef","host":""}"#).is_err()
    );
    assert!(parse_grant(b"not json").is_err());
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

fn record(state: &str) -> Vec<u8> {
    format!(r#"{{"name":"rev","kind":"claude","state":"{state}"}}"#).into_bytes()
}

/// A loopback gateway that answers 202 and keeps every body it was posted.
async fn gateway() -> (
    String,
    std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!(
        "http://127.0.0.1:{}/v1/push",
        listener.local_addr().expect("addr").port()
    );
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let bodies = std::sync::Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((mut conn, _)) = listener.accept().await {
            let mut raw = vec![0u8; 4096];
            let n = conn.read(&mut raw).await.expect("read");
            let text = String::from_utf8_lossy(&raw[..n]).into_owned();
            let body = text.split("\r\n\r\n").nth(1).expect("body");
            bodies
                .lock()
                .expect("lock")
                .push(serde_json::from_str(body).expect("json body"));
            conn.write_all(b"HTTP/1.1 202 Accepted\r\nConnection: close\r\n\r\n")
                .await
                .expect("reply");
        }
    });
    (url, seen)
}

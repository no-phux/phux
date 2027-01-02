use std::path::PathBuf;

use super::*;
use crate::commands::doctor::Status;

/// A self-signed certificate whose `notAfter` is `days` from now, as
/// PEM in `dir`; the doctor reads only its validity.
fn cert_expiring_in(dir: &std::path::Path, file: &str, days: i64) -> PathBuf {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::new(vec!["client".to_owned()]).unwrap();
    let at = (jiff::Timestamp::now() + jiff::SignedDuration::from_hours(24 * days))
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date();
    params.not_after = rcgen::date_time_ymd(
        i32::from(at.year()),
        u8::try_from(at.month()).unwrap(),
        u8::try_from(at.day()).unwrap(),
    );
    let path = dir.join(file);
    std::fs::write(&path, params.self_signed(&key).unwrap().pem()).unwrap();
    path
}

fn remote(
    name: &str,
    cert: Option<PathBuf>,
    key: Option<&str>,
) -> crate::commands::remote::RemoteEntry {
    crate::commands::remote::RemoteEntry {
        index: 0,
        name: name.to_owned(),
        endpoint: format!("quic://{name}:8788"),
        token_file: None,
        cert_fingerprint: None,
        tls_server_name: None,
        session: None,
        ssh: Some(format!("me@{name}")),
        direct: None,
        remote_phux: None,
        client_cert: cert,
        client_key: key.map(PathBuf::from),
        color: None,
        paused: false,
    }
}

/// Client certificates pass while good for more than the renewal
/// window, and one inside it, expired, unreadable, or half-named warns
/// with the command that fixes that remote.
#[test]
fn client_certificates_due_for_renewal_warn_with_the_remedy() {
    let dir = tempfile::tempdir().unwrap();
    let now = jiff::Timestamp::now().as_second();
    let fresh = cert_expiring_in(dir.path(), "fresh.pem", 80);
    let soon = cert_expiring_in(dir.path(), "soon.pem", 5);
    let gone = cert_expiring_in(dir.path(), "gone.pem", -3);

    let none = client_certs_check(&[remote("bare", None, None)], now);
    assert_eq!(none.status, Status::Pass, "{none:?}");

    let good = client_certs_check(&[remote("mini", Some(fresh.clone()), Some("/k"))], now);
    assert_eq!(good.status, Status::Pass, "{good:?}");
    assert!(good.detail.contains("first expires"), "{good:?}");

    let due = client_certs_check(
        &[
            remote("mini", Some(fresh), Some("/k")),
            remote("soon", Some(soon), Some("/k")),
            remote("gone", Some(gone), Some("/k")),
            remote("lost", Some(dir.path().join("missing.pem")), Some("/k")),
            remote("half", None, Some("/k")),
        ],
        now,
    );
    assert_eq!(due.status, Status::Warn, "{due:?}");
    assert!(due.detail.contains("soon: expires on"), "{due:?}");
    assert!(due.detail.contains("gone: expired on"), "{due:?}");
    assert!(due.detail.contains("lost: at"), "{due:?}");
    assert!(due.detail.contains("half: names only one"), "{due:?}");
    assert!(!due.detail.contains("mini"), "{due:?}");
    let hint = due.hint.unwrap_or_default();
    for remedy in [
        "phux host renew soon",
        "phux host renew gone",
        "phux host add me@lost",
        "phux host add me@half",
    ] {
        assert!(hint.contains(remedy), "{hint}");
    }
}

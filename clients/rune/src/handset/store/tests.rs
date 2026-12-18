use super::*;

pub(crate) const CHAIN: &str =
    "-----BEGIN CERTIFICATE-----\nMIIBszCCAVmgAwIBAgIUQ2hhaW4=\n-----END CERTIFICATE-----\n";

pub(crate) fn token() -> String {
    "ef".repeat(32)
}

pub(crate) fn invite_configuration(host: &str) -> Value {
    json!({
        "endpoint": format!("quic://{host}:8788"),
        "certificate_pin": "ab".repeat(32),
        "authority_ca": format!("sha256:{}", "cd".repeat(32)),
        "token": token(),
    })
}

pub(crate) fn issued(host: &str) -> Issued {
    Issued {
        configuration: invite_configuration(host),
        chain_pem: CHAIN.to_owned(),
        key: Arc::new(DeviceKey::generate().unwrap()),
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "phux-handset-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join(FILE_NAME)
}

#[test]
fn a_saved_computer_round_trips_and_opens_with_its_secrets_and_key() {
    let path = scratch("round-trip");
    let store = Store::at(Some(path.clone()), Credentials::memory());
    assert!(store.computers().is_empty());
    assert!(store.last().is_none());
    let first = issued("mini.tailnet.ts.net");
    let saved = store.save(&first, Some("Studio mini")).unwrap();
    assert_eq!(saved.label(), "Studio mini");
    assert_eq!(saved.host(), "mini.tailnet.ts.net");
    assert_eq!(store.computers(), vec![saved.clone()]);
    assert_eq!(store.last(), Some(saved.clone()));

    let opened = store.open(&saved.endpoint, true).unwrap();
    assert_eq!(opened.configuration["token"], token());
    assert_eq!(opened.configuration["chain_pem"], CHAIN);
    assert_eq!(opened.configuration["resume"], true);
    assert_eq!(opened.configuration["name"], "Studio mini");
    assert_eq!(opened.signer.public_point(), first.key.public_point());
    let parsed: Configuration = serde_json::from_value(opened.configuration).unwrap();
    assert!(parsed.target_with_identity(Some(opened.signer)).is_ok());

    // A second pairing lists first and opens next; the first stays.
    let other = store.save(&issued("laptop.local"), None).unwrap();
    assert_eq!(store.computers(), vec![other.clone(), saved.clone()]);
    assert_eq!(store.last(), Some(other));
    store.open(&saved.endpoint, false).unwrap();
    assert_eq!(store.last(), Some(saved));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn secrets_and_keys_never_reach_the_computers_file() {
    let path = scratch("secrets");
    let store = Store::at(Some(path.clone()), Credentials::memory());
    let staged = issued("mini.local");
    store.save(&staged, Some("mini")).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("quic://mini.local:8788"));
    assert!(!text.contains(&token()), "the token stays in the key store");
    assert!(
        !text.contains("CERTIFICATE"),
        "the chain stays in the key store"
    );
    assert!(!text.contains("chain_pem") && !text.contains("\"token\""));
    let pkcs8_prefix = hex(&staged.key.pkcs8()[..8]);
    assert!(!text.contains(&pkcs8_prefix));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn forgetting_removes_the_record_secrets_and_unshared_key() {
    let credentials = Credentials::memory();
    let store = Store::at(None, credentials.clone());
    // Without a file nothing lists, but secrets still land in the store.
    let staged = issued("mini.local");
    let saved = store.save(&staged, None).unwrap();
    assert!(
        credentials
            .read(&secret_service(&saved.endpoint))
            .unwrap()
            .is_some()
    );

    let path = scratch("forget");
    let store = Store::at(Some(path.clone()), credentials.clone());
    let saved = store.save(&staged, None).unwrap();
    store.forget(&saved.endpoint).unwrap();
    assert!(store.computers().is_empty());
    assert!(store.last().is_none());
    assert!(
        credentials
            .read(&secret_service(&saved.endpoint))
            .unwrap()
            .is_none()
    );
    assert!(Keys::new(credentials).load(&saved.key_id).is_err());
    assert!(store.open(&saved.endpoint, false).is_err());
    store.forget(&saved.endpoint).unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn a_chain_that_is_not_pem_is_refused_before_anything_is_written() {
    let credentials = Credentials::memory();
    let path = scratch("refused");
    let store = Store::at(Some(path.clone()), credentials.clone());
    let mut bad = issued("mini.local");
    bad.chain_pem = "not a chain".to_owned();
    assert!(store.save(&bad, None).is_err());
    assert!(!path.exists());
    assert!(Keys::new(credentials).load(&bad.key.key_id()).is_err());
}

#[test]
fn banners_call_a_host_by_its_first_label() {
    assert_eq!(banner_name("mini.tailnet.ts.net"), "mini");
    assert_eq!(banner_name("Studio mini"), "Studio mini");
    assert_eq!(banner_name("192.168.1.2"), "192.168.1.2");
}

#[cfg(unix)]
#[test]
fn a_repairing_whose_record_cannot_be_written_keeps_the_earlier_secrets() {
    use std::os::unix::fs::PermissionsExt;
    let path = scratch("rollback");
    let store = Store::at(Some(path.clone()), Credentials::memory());
    let saved = store.save(&issued("mini.local"), Some("mini")).unwrap();
    let dir = path.parent().unwrap();
    let mut again = issued("mini.local");
    again.configuration["token"] = json!("12".repeat(32));
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let failed = store.save(&again, Some("mini"));
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(failed.is_err(), "the record could not be written");
    let opened = store.open(&saved.endpoint, false).unwrap();
    assert_eq!(
        opened.configuration["token"],
        token(),
        "the earlier secrets"
    );
    assert_eq!(store.computers(), vec![saved]);
    let _ = std::fs::remove_dir_all(dir);
}

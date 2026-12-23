use std::os::unix::fs::PermissionsExt as _;

use super::*;

#[test]
fn the_key_is_created_owner_only_once_and_keeps_the_endpoint_id() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = secret_path(dir.path());
    let first = load_or_create_secret(&path).expect("created");
    let mode = std::fs::metadata(&path).expect("key").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "the key is owner-only");
    let again = load_or_create_secret(&path).expect("reloaded");
    assert_eq!(
        first.public(),
        again.public(),
        "the endpoint id survives restarts"
    );
    assert_eq!(endpoint_id(&path).expect("id"), first.public());
}

/// Adversarial: a key other accounts can read hands them the endpoint id's
/// identity, so it is refused rather than used.
#[test]
fn a_key_others_can_read_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = secret_path(dir.path());
    load_or_create_secret(&path).expect("created");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    let refused = load_or_create_secret(&path).map(|key| key.public());
    assert!(refused.is_err(), "{refused:?}");
}

#[test]
fn a_file_without_a_key_is_refused_not_replaced() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = secret_path(dir.path());
    std::fs::create_dir_all(path.parent().expect("dir")).expect("dir");
    std::fs::write(&path, "not a key").expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    assert!(load_or_create_secret(&path).is_err());
    assert_eq!(std::fs::read_to_string(&path).expect("kept"), "not a key");
}

#[test]
fn iroh_relays_parse_or_name_the_bad_entry() {
    let urls = super::relay_urls(&["https://relay.example.com".to_owned()]);
    assert!(matches!(urls.as_deref(), Ok([_])), "{urls:?}");
    let refused = super::relay_urls(&["https://ok.example".to_owned(), "not a url".to_owned()]);
    assert!(
        matches!(&refused, Err(err) if err.contains("\"not a url\"")),
        "{refused:?}"
    );
}

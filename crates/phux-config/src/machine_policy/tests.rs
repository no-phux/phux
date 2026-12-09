#![cfg(unix)]

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use super::{Feature, MachinePolicy, Store};

/// A private policy directory holding `policy.toml` with `text`, and the
/// uid that owns them (the test's own user stands in for root).
fn policy_dir(text: &str) -> (tempfile::TempDir, PathBuf, u32) {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let path = dir.path().join("policy.toml");
    std::fs::write(&path, text).expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    let owner = std::fs::metadata(&path).expect("stat").uid();
    (dir, path, owner)
}

fn read(text: &str) -> MachinePolicy {
    let (_dir, path, owner) = policy_dir(text);
    MachinePolicy::read_from(&path, owner)
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

fn untrusted(policy: &MachinePolicy) -> (String, Option<String>) {
    match &policy.store {
        Store::Untrusted { reason, fix } => (reason.clone(), fix.clone()),
        other => panic!("expected untrusted, got {other:?}"),
    }
}

#[test]
fn no_directory_or_no_file_locks_nothing() {
    let (dir, _path, owner) = policy_dir("");
    std::fs::remove_file(dir.path().join("policy.toml")).expect("rm");
    for path in [
        dir.path().join("none/policy.toml"),
        dir.path().join("policy.toml"),
    ] {
        let policy = MachinePolicy::read_from(&path, owner);
        assert_eq!(policy.store, Store::Absent);
        assert!(Feature::ALL.iter().all(|&f| policy.lock(f).is_none()));
    }
}

#[test]
fn an_empty_file_allows_everything() {
    let policy = read("");
    assert!(matches!(policy.store, Store::Valid(_)));
    assert!(Feature::ALL.iter().all(|&f| policy.lock(f).is_none()));
}

#[test]
fn allow_remote_false_also_locks_pairing_and_relays_but_not_forwarding() {
    let policy = read("allow-remote = false\n");
    for feature in [Feature::Remote, Feature::Pairing, Feature::Relay] {
        assert_eq!(
            policy.lock(feature).as_deref(),
            Some("allow-remote is false")
        );
    }
    assert_eq!(policy.lock(Feature::Forwarding), None);
}

#[test]
fn each_key_locks_its_own_feature() {
    for feature in [Feature::Pairing, Feature::Relay, Feature::Forwarding] {
        let policy = read(&format!("{} = false\n", feature.key()));
        for other in Feature::ALL {
            let locked = policy.lock(other);
            if other == feature {
                assert_eq!(locked, Some(format!("{} is false", feature.key())));
            } else {
                assert_eq!(locked, None, "{} locked {}", feature.key(), other.key());
            }
        }
    }
}

#[test]
fn a_newer_min_version_locks_everything_and_an_older_one_nothing() {
    let newer = read("min-version = \"9999.0.0\"\n");
    for feature in Feature::ALL {
        let cause = newer.lock(feature).expect("locked");
        assert!(cause.contains("min-version is 9999.0.0"), "{cause}");
        assert!(cause.contains("upgrade phux"), "{cause}");
    }
    let older = read("min-version = \"0.1\"\n");
    assert!(Feature::ALL.iter().all(|&f| older.lock(f).is_none()));
}

#[test]
fn unknown_keys_warn_and_apply_the_rest() {
    let policy = read("allow-relay = false\nallow-tailnet = false\n");
    assert_eq!(
        policy.lock(Feature::Relay).as_deref(),
        Some("allow-relay is false")
    );
    let warnings = policy.warnings();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("`allow-tailnet`"), "{warnings:?}");
}

#[test]
fn a_file_that_does_not_parse_is_untrusted_and_locks_everything() {
    for text in [
        "allow-remote = \"no\"\n",
        "allow-remote = \n",
        "min-version = \"soon\"\n",
    ] {
        let policy = read(text);
        let (reason, fix) = untrusted(&policy);
        assert!(reason.contains("policy.toml"), "{text}: {reason}");
        assert_eq!(fix, None);
        assert!(
            Feature::ALL.iter().all(|&f| policy.lock(f).is_some()),
            "{text}"
        );
        assert_eq!(policy.managed_by(), None);
    }
}

#[test]
fn a_file_others_can_write_is_untrusted_with_the_chmod_that_fixes_it() {
    let (_dir, path, owner) = policy_dir("managed-by = \"Example IT\"\n");
    chmod(&path, 0o666);
    let policy = MachinePolicy::read_from(&path, owner);
    let (reason, fix) = untrusted(&policy);
    assert!(reason.contains("has mode 0666"), "{reason}");
    assert_eq!(fix, Some(format!("sudo chmod go-w {}", path.display())));
    assert!(Feature::ALL.iter().all(|&f| policy.lock(f).is_some()));
}

#[test]
fn a_directory_others_can_write_is_untrusted() {
    let (dir, path, owner) = policy_dir("");
    chmod(dir.path(), 0o777);
    let (reason, fix) = untrusted(&MachinePolicy::read_from(&path, owner));
    assert!(reason.contains("has mode 0777"), "{reason}");
    assert_eq!(
        fix,
        Some(format!("sudo chmod go-w {}", dir.path().display()))
    );
}

#[test]
fn a_file_root_does_not_own_is_untrusted_with_the_chown_that_fixes_it() {
    let (_dir, path, owner) = policy_dir("");
    // The directory check runs first, so require a different owner for both.
    let (reason, fix) = untrusted(&MachinePolicy::read_from(&path, owner + 1));
    assert!(
        reason.contains(&format!("owned by uid {owner}")),
        "{reason}"
    );
    assert!(reason.contains("must be owned by root"), "{reason}");
    assert!(fix.expect("fix").starts_with("sudo chown root "));
}

#[test]
fn a_symbolic_link_is_untrusted() {
    let (dir, real, owner) = policy_dir("");
    let link = dir.path().join("link.toml");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");
    let (reason, fix) = untrusted(&MachinePolicy::read_from(&link, owner));
    assert!(reason.contains("symbolic link"), "{reason}");
    assert!(fix.expect("fix").contains("copy the file into place"));
}

#[test]
fn the_refusal_says_what_why_and_who() {
    let (_dir, path, owner) = policy_dir("allow-pairing = false\nmanaged-by = \"Example IT\"\n");
    let policy = MachinePolicy::read_from(&path, owner);
    assert_eq!(
        policy.refusal(Feature::Pairing),
        Some(format!(
            "pairing is turned off by the machine policy that Example IT manages on this \
             machine: allow-pairing is false in {}",
            path.display()
        ))
    );
    assert_eq!(policy.refusal(Feature::Remote), None);
}

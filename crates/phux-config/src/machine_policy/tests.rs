#![cfg(unix)]

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use super::{Feature, MachinePolicy, Store};
mod rules;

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

#[test]
fn managed_routes_cannot_override_a_lock_or_disagree() -> std::io::Result<()> {
    let mut policy = read("[ws-dial-plugin]\npath='/opt/dial'\nargs=['corporate']");
    assert!(
        policy
            .ws_plugin(false)?
            .is_some_and(|route| route.args == ["corporate"])
    );
    assert!(policy.ws_plugin(true)?.is_none());
    policy.profile = Some(read("[ws-dial-plugin]\npath='/opt/other'").file);
    assert!(policy.ws_plugin(false).is_err());
    policy.profile = Some(read("allow-remote=false").file);
    assert!(policy.ws_plugin(false).is_err());
    assert!(read("[ws-listen-plugin]\npath='relative'").untrusted());
    assert!(read("[ws-dial-plugin]\npath='/opt/path'\nsha256='short'").untrusted());
    Ok(())
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

fn untrusted(policy: &MachinePolicy) -> (String, Option<String>) {
    match &policy.file.store {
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
        assert_eq!(policy.file.store, Store::Absent);
        assert!(Feature::ALL.iter().all(|&f| policy.lock(f).is_none()));
    }
}

#[test]
fn an_empty_file_allows_everything() {
    let policy = read("");
    assert!(matches!(policy.file.store, Store::Valid(_)));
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

/// A private profile directory holding `sh.phux.policy.plist` with `dict`,
/// in binary or XML form.
#[cfg(target_os = "macos")]
fn profile(dict: plist::Dictionary, binary: bool) -> (tempfile::TempDir, super::Source) {
    let dir = tempfile::tempdir().expect("tempdir");
    chmod(dir.path(), 0o755);
    let path = dir.path().join("sh.phux.policy.plist");
    let value = plist::Value::Dictionary(dict);
    if binary {
        value.to_file_binary(&path).expect("write");
    } else {
        value.to_file_xml(&path).expect("write");
    }
    chmod(&path, 0o644);
    let owner = std::fs::metadata(&path).expect("stat").uid();
    let source = super::Source::read_profile(&path, owner);
    (dir, source)
}

#[cfg(target_os = "macos")]
fn dict(pairs: &[(&str, plist::Value)]) -> plist::Dictionary {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

#[cfg(target_os = "macos")]
#[test]
fn a_profile_reads_the_same_keys_in_binary_or_xml_and_skips_payload_keys() {
    for binary in [true, false] {
        let (_dir, source) = profile(
            dict(&[
                ("allow-remote", false.into()),
                ("managed-by", "Example IT".into()),
                ("PayloadUUID", "9F1C-0000".into()),
                ("PayloadVersion", 1.into()),
            ]),
            binary,
        );
        let policy = MachinePolicy {
            file: super::Source {
                path: "/etc/phux/policy.toml".into(),
                store: Store::Absent,
            },
            profile: Some(source),
        };
        assert_eq!(
            policy.lock(Feature::Remote).as_deref(),
            Some("allow-remote is false")
        );
        assert_eq!(policy.lock(Feature::Forwarding), None);
        assert_eq!(policy.managed_by(), Some("Example IT"));
        assert_eq!(policy.warnings(), Vec::<String>::new(), "binary={binary}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn the_stricter_of_file_and_profile_wins_and_the_refusal_names_the_one_that_locked() {
    let (_file_dir, file_path, owner) = policy_dir("allow-forwarding = false\n");
    let (_profile_dir, profile) = profile(dict(&[("allow-relay", false.into())]), true);
    let profile_path = profile.path.clone();
    let policy = MachinePolicy {
        file: super::Source::read_file(&file_path, owner),
        profile: Some(profile),
    };
    let (source, _) = policy.locking(Feature::Forwarding).expect("file locks");
    assert_eq!(source.path, file_path);
    let refusal = policy.refusal(Feature::Relay).expect("profile locks");
    assert!(
        refusal.ends_with(&format!(
            "allow-relay is false in {}",
            profile_path.display()
        )),
        "{refusal}"
    );
    assert_eq!(policy.lock(Feature::Remote), None);
    assert!(!policy.untrusted());
}

#[cfg(target_os = "macos")]
#[test]
fn an_untrusted_profile_locks_everything() {
    let (_dir, source) = profile(dict(&[]), true);
    chmod(&source.path, 0o666);
    let owner = std::fs::metadata(&source.path).expect("stat").uid();
    let policy = MachinePolicy {
        file: super::Source {
            path: "/etc/phux/policy.toml".into(),
            store: Store::Absent,
        },
        profile: Some(super::Source::read_profile(&source.path, owner)),
    };
    assert!(policy.untrusted());
    assert!(Feature::ALL.iter().all(|&f| policy.lock(f).is_some()));

    let (_dir, wrong_type) = profile(dict(&[("allow-remote", "no".into())]), false);
    assert!(matches!(wrong_type.store, Store::Untrusted { .. }));
}

#[test]
fn websocket_origins_pin_only_when_set_and_two_sources_keep_what_both_name() {
    assert_eq!(read("").websocket_origins(), None);
    assert_eq!(
        read("websocket-origins = []\n").websocket_origins(),
        Some(Vec::new())
    );
    let (_dir_a, file_path, owner) =
        policy_dir("websocket-origins = [\"https://a.example\", \"https://b.example\"]\n");
    let (_dir_b, second_path, _) = policy_dir("websocket-origins = [\"https://b.example\"]\n");
    let policy = MachinePolicy {
        file: super::Source::read_file(&file_path, owner),
        profile: Some(super::Source::read_file(&second_path, owner)),
    };
    assert_eq!(
        policy.websocket_origins(),
        Some(vec!["https://b.example".to_owned()])
    );
}

#[test]
fn an_untrusted_or_too_new_policy_admits_no_web_page() {
    let (_dir, path, owner) = policy_dir("");
    chmod(&path, 0o666);
    assert_eq!(
        MachinePolicy::read_from(&path, owner).websocket_origins(),
        Some(Vec::new())
    );
    let newer = read("min-version = \"9999.0.0\"\nwebsocket-origins = [\"https://a.example\"]\n");
    assert_eq!(newer.websocket_origins(), Some(Vec::new()));
}

#[test]
fn audit_reads_policy_requires_full_when_set_or_untrusted() {
    use crate::AuditReads;

    let empty = read("");
    assert_eq!(empty.audit_reads(), None);
    assert_eq!(
        empty.effective_audit_reads(AuditReads::Summary),
        AuditReads::Summary
    );
    assert_eq!(
        empty.effective_audit_reads(AuditReads::Full),
        AuditReads::Full
    );

    let full = read("audit-reads = \"full\"\n");
    assert_eq!(full.audit_reads(), Some(AuditReads::Full));
    assert_eq!(
        full.effective_audit_reads(AuditReads::Summary),
        AuditReads::Full
    );

    let summary = read("audit-reads = \"summary\"\n");
    assert_eq!(summary.audit_reads(), Some(AuditReads::Summary));
    assert_eq!(
        summary.effective_audit_reads(AuditReads::Summary),
        AuditReads::Summary
    );
    assert_eq!(
        summary.effective_audit_reads(AuditReads::Full),
        AuditReads::Full
    );

    // Stricter wins across file and profile.
    let (_dir_a, file_path, owner) = policy_dir("audit-reads = \"summary\"\n");
    let (_dir_b, second_path, _) = policy_dir("audit-reads = \"full\"\n");
    let combined = MachinePolicy {
        file: super::Source::read_file(&file_path, owner),
        profile: Some(super::Source::read_file(&second_path, owner)),
    };
    assert_eq!(combined.audit_reads(), Some(AuditReads::Full));
    assert_eq!(
        combined.effective_audit_reads(AuditReads::Summary),
        AuditReads::Full
    );

    // Untrusted policy fails closed to full audit logging.
    let (_dir, path, owner) = policy_dir("");
    chmod(&path, 0o666);
    assert_eq!(
        MachinePolicy::read_from(&path, owner).audit_reads(),
        Some(AuditReads::Full)
    );
}

#[test]
fn browser_guests_type_where_every_policy_that_is_there_says_so() {
    let said = |text| read(text).allows_browser_guests_to_type();
    assert_eq!(said(""), Some(false), "a policy is enough to say no");
    assert_eq!(said("allow-browser-guests-type = false\n"), Some(false));
    assert_eq!(said("allow-browser-guests-type = true\n"), Some(true));
    let newer = "min-version = \"9999.0.0\"\nallow-browser-guests-type = true\n";
    assert_eq!(said(newer), Some(false));

    let (_dir_a, says_so, owner) = policy_dir("allow-browser-guests-type = true\n");
    let (_dir_b, does_not, _) = policy_dir("");
    let absent = says_so.with_file_name("absent.toml");
    for (second, allowed) in [(&does_not, false), (&says_so, true), (&absent, true)] {
        let policy = MachinePolicy {
            file: super::Source::read_file(&says_so, owner),
            profile: Some(super::Source::read_file(second, owner)),
        };
        assert_eq!(policy.allows_browser_guests_to_type(), Some(allowed));
    }
    let none = MachinePolicy::read_from(&absent, owner);
    assert_eq!(none.allows_browser_guests_to_type(), None);
    chmod(&says_so, 0o666);
    let untrusted = MachinePolicy::read_from(&says_so, owner);
    assert_eq!(untrusted.allows_browser_guests_to_type(), Some(false));
}

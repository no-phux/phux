//! Forensic capture of a failed run: filesystem safety, staging,
//! quiescence, size limits and trusted output paths.

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::super::capture::*;
use super::super::diagnostics::sha256;
use super::{Fixture, Reply, UDID, error, trace};

pub(super) const FIRST_FAILURE: &[u8] =
    b"{\"schema\":1,\"error\":\"SYNTHETIC first native failure\"}\n";
pub(super) const PROBE_STATE: &[u8] =
    b"{\"schema\":1,\"composer_step\":\"receipt\",\"send_queued\":true}";
pub(super) const TREE: &[u8] = b"{\"synthetic\":\"tree\"}";

/// A launched lane with a sealed trace for `prefix`, whose cooperative app
/// answers everything else; `respond` may intercept first.
pub(super) fn fixture(
    prefix: &'static str,
    mut respond: impl FnMut(&[String]) -> Option<Reply> + 'static,
) -> Fixture {
    let mut fixture =
        Fixture::cooperative(move |argv, app| respond(argv).unwrap_or_else(|| app(argv)));
    fixture.lane.diagnostic_prefixes = vec![prefix];
    let stem = fixture
        .documents()
        .join(format!("{prefix}rune-connection-diagnostics"));
    fs::write(stem.with_extension("jsonl"), trace(false)).unwrap();
    fs::write(
        stem.with_extension("status.json"),
        r#"{"complete":true,"failed":false,"events":8}"#,
    )
    .unwrap();
    fixture
}

pub(super) fn inert(prefix: &'static str) -> Fixture {
    fixture(prefix, |_| None)
}

pub(super) fn seed(documents: &Path, report: Option<&[u8]>, tree: Option<&[u8]>) {
    let gate = &b"{\"schema\":1,\"frame_shown\":true,\"input_ready\":true}"[..];
    #[rustfmt::skip]
    let files = [
        ("rune-qualification.json", report), ("rune-tree.json", tree),
        ("rune-input-gate.json", Some(gate)), ("rune-probe-state.json", Some(PROBE_STATE)),
        ("qualification-connection.json", Some(b"CREDENTIAL-SENTINEL")),
        ("preferences.json", Some(b"PRIVATE-PREFERENCES")), ("unexpected.json", Some(b"UNLISTED")),
    ];
    for (name, data) in files {
        if let Some(data) = data {
            fs::write(documents.join(name), data).unwrap();
        }
    }
}

pub(super) fn seed_default(fixture: &Fixture) {
    seed(&fixture.documents(), Some(FIRST_FAILURE), Some(TREE));
}

pub(super) fn retained(fixture: &Fixture, name: &str) -> PathBuf {
    fixture.out(DIRECTORY).join(name)
}

pub(super) fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

pub(super) fn rows(receipt: &Value) -> &Vec<Value> {
    receipt["files"].as_array().unwrap()
}

pub(super) fn row<'a>(receipt: &'a Value, source: &str) -> &'a Value {
    rows(receipt)
        .iter()
        .find(|row| row["source"] == source)
        .unwrap()
}

pub(super) fn all_rejected(receipt: &Value) -> bool {
    rows(receipt).iter().all(|row| row["status"] == "rejected")
}

pub(super) fn limitation(receipt: &Value) -> &str {
    receipt["limitation"].as_str().unwrap_or_default()
}

pub(super) fn receipt(fixture: &Fixture) -> Value {
    fixture.lane.failure_evidence_receipt.clone().unwrap()
}

/// Only allowlisted, private, credential-free copies, each receipted with
/// its true size and hash.
pub(super) fn assert_private_allowlist(fixture: &Fixture) {
    let directory = fixture.out(DIRECTORY);
    assert_eq!(mode(&directory), 0o700);
    let receipt = receipt(fixture);
    let permitted: Vec<&str> = rows(&receipt)
        .iter()
        .map(|row| row["file"].as_str().unwrap())
        .collect();
    assert!(!permitted.contains(&"qualification-connection.json"));
    for entry in fs::read_dir(&directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            permitted.contains(&&*name) || name == "receipt.json",
            "{name}"
        );
        assert_eq!(mode(&path), 0o600);
        let data = fs::read_to_string(&path).unwrap_or_default();
        assert!(!data.contains("CREDENTIAL-SENTINEL") && !data.contains("PRIVATE-PREFERENCES"));
    }
    for row in rows(&receipt)
        .iter()
        .filter(|row| row["status"] == "UNVALIDATED")
    {
        let data = fs::read(directory.join(row["file"].as_str().unwrap())).unwrap();
        assert_eq!(row["bytes"], data.len());
        assert_eq!(row["sha256"], sha256(&data));
    }
}

pub(super) fn host_failure(_: &mut super::super::lane::Lane) -> anyhow::Result<()> {
    anyhow::bail!("original host failure")
}

#[test]
fn failed_shutdown_records_rejects_without_reading_mutable_native_bytes() {
    let mut fixture = fixture("", |argv| {
        (argv[..2] == ["simctl", "shutdown"]).then_some(Reply::Stall)
    });
    seed_default(&fixture);
    fixture.lane.failure_evidence_requested = true;
    assert!(error(fixture.lane.cleanup()).contains("shutdown"));
    let receipt = receipt(&fixture);
    assert_eq!(receipt["quiescent"], false);
    assert!(limitation(&receipt).contains("no bytes copied"));
    assert!(all_rejected(&receipt));
    let names: Vec<_> = fs::read_dir(fixture.out(DIRECTORY))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["receipt.json"]);
    assert_eq!(fixture.simctl().last().unwrap(), &["delete", UDID]);
}

#[test]
fn symlink_hardlink_directory_fifo_sources_are_rejected_without_credentials() {
    for kind in ["symlink", "hardlink", "directory", "fifo"] {
        let mut fixture = inert("");
        let documents = fixture.documents();
        let secret = documents.join("qualification-connection.json");
        fs::write(&secret, "CREDENTIAL-SENTINEL").unwrap();
        let path = documents.join("rune-qualification.json");
        match kind {
            "symlink" => symlink(&secret, &path).unwrap(),
            "hardlink" => fs::hard_link(&secret, &path).unwrap(),
            "directory" => fs::create_dir(&path).unwrap(),
            _ => {
                nix::unistd::mkfifo(&path, nix::sys::stat::Mode::from_bits_truncate(0o600))
                    .unwrap();
            }
        }
        let receipt = fixture
            .lane
            .preserve_failure_evidence(true)
            .unwrap()
            .unwrap();
        assert_eq!(rows(&receipt)[0]["status"], "rejected", "{kind}");
        assert!(!retained(&fixture, "rune-qualification.json").exists());
        assert_private_allowlist(&fixture);
    }
}

#[test]
fn symlinked_container_or_ancestor_is_rejected() {
    for ancestor in [false, true] {
        let mut fixture = inert("");
        seed_default(&fixture);
        let alias = fixture.root.join("scratch/alias");
        let target = if ancestor {
            fixture.root.clone()
        } else {
            fixture.documents()
        };
        symlink(target, &alias).unwrap();
        fixture.lane.documents = Some(if ancestor {
            alias.join("documents")
        } else {
            alias
        });
        let receipt = fixture
            .lane
            .preserve_failure_evidence(true)
            .unwrap()
            .unwrap();
        assert!(limitation(&receipt).contains("unsafe"));
        assert!(all_rejected(&receipt));
    }
}

#[test]
fn existing_forensic_destination_is_never_reused_even_if_symlinked() {
    let mut fixture = inert("");
    seed_default(&fixture);
    symlink(fixture.documents(), fixture.out(DIRECTORY)).unwrap();
    assert!(fixture.lane.preserve_failure_evidence(true).is_err());
    let report = fs::read(fixture.documents().join("rune-qualification.json")).unwrap();
    assert_eq!(report, FIRST_FAILURE);
    assert!(!fixture.documents().join("receipt.json").exists());
}

#[test]
fn staging_moves_only_the_background_inode_without_reading_before_quiescence() {
    let mut fixture = inert("");
    let source = fixture.documents().join("rune-background.json");
    fs::write(&source, "original late acknowledgement").unwrap();
    let inode = fs::metadata(&source).unwrap().ino();
    // Unreadable: staging must move the inode without opening it.
    fs::set_permissions(&source, fs::Permissions::from_mode(0o200)).unwrap();
    fixture.lane.stage_failure_background().unwrap();
    let staged = fixture
        .documents()
        .join(STAGING_DIRECTORY)
        .join("rune-background.json");
    assert_eq!(fs::metadata(&staged).unwrap().ino(), inode);
    assert!(!source.exists());
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&source, "later seal acknowledgement").unwrap();
    fixture.lane.preserve_failure_evidence(true).unwrap();
    let before = fs::read_to_string(retained(&fixture, "rune-background.before-seal.json"));
    assert_eq!(before.unwrap(), "original late acknowledgement");
    let after = fs::read_to_string(retained(&fixture, "rune-background.json"));
    assert_eq!(after.unwrap(), "later seal acknowledgement");
}

#[test]
fn preexisting_staging_directory_is_never_reused_or_collected() {
    let mut fixture = inert("");
    let original = fixture.documents().join("rune-background.json");
    fs::write(&original, "original").unwrap();
    let staged = fixture.documents().join(STAGING_DIRECTORY);
    fs::create_dir(&staged).unwrap();
    fs::write(staged.join("rune-background.json"), "CREDENTIAL-SENTINEL").unwrap();
    assert!(fixture.lane.stage_failure_background().is_err());
    assert_eq!(fs::read_to_string(&original).unwrap(), "original");
    fixture.lane.preserve_failure_evidence(true).unwrap();
    assert!(!retained(&fixture, "rune-background.before-seal.json").exists());
    assert_private_allowlist(&fixture);
}

#[test]
fn copy_error_for_one_file_does_not_discard_other_native_bytes() {
    let mut fixture = inert("");
    seed_default(&fixture);
    let report = fixture.documents().join("rune-qualification.json");
    fs::set_permissions(&report, fs::Permissions::from_mode(0o000)).unwrap();
    let receipt = fixture
        .lane
        .preserve_failure_evidence(true)
        .unwrap()
        .unwrap();
    assert_eq!(
        row(&receipt, "rune-qualification.json")["status"],
        "rejected"
    );
    assert_eq!(
        fs::read(retained(&fixture, "rune-tree.json")).unwrap(),
        TREE
    );
    assert!(
        !receipt
            .to_string()
            .contains(&*fixture.root.to_string_lossy())
    );
}

#[test]
fn changed_source_is_rejected_instead_of_labelled_a_final_capture() {
    let fixture = inert("");
    seed_default(&fixture);
    let path = fixture.documents().join("rune-qualification.json");
    let before = nix::sys::stat::stat(&path).unwrap();
    assert!(unchanged(&before, &nix::sys::stat::stat(&path).unwrap()));
    fs::write(
        &path,
        b"changed and longer than before, so its size differs too",
    )
    .unwrap();
    assert!(!unchanged(&before, &nix::sys::stat::stat(&path).unwrap()));
    let linked = fixture.documents().join("second-link");
    fs::hard_link(&path, &linked).unwrap();
    let after = nix::sys::stat::stat(&path).unwrap();
    fs::remove_file(&linked).unwrap();
    assert!(!unchanged(&after, &nix::sys::stat::stat(&path).unwrap()));
}

#[test]
fn missing_container_is_explicit_and_unowned_launch_has_no_forensic_capture() {
    let mut fixture = inert("");
    fixture.lane.documents = None;
    let receipt = fixture
        .lane
        .preserve_failure_evidence(true)
        .unwrap()
        .unwrap();
    assert!(limitation(&receipt).contains("container unavailable"));
    assert!(all_rejected(&receipt));
    let mut fixture = inert("");
    fixture.lane.diagnostic_prefixes.clear();
    assert!(
        fixture
            .lane
            .preserve_failure_evidence(true)
            .unwrap()
            .is_none()
    );
    assert!(!fixture.out(DIRECTORY).exists());
}

#[test]
fn seal_receipts_retained_independently_when_trace_and_tree_are_missing() {
    for prefix in ["", "resume-"] {
        let mut fixture = inert(prefix);
        let documents = fixture.documents();
        seed(&documents, Some(FIRST_FAILURE), None);
        fs::remove_file(documents.join(format!("{prefix}rune-connection-diagnostics.jsonl")))
            .unwrap();
        let pending = format!("{prefix}rune-connection-diagnostics.status.pending");
        fs::write(documents.join(&pending), "{\"complete\":").unwrap();
        fixture.lane.failure_evidence_requested = true;
        fixture.lane.cleanup().unwrap();
        assert_eq!(
            fs::read_to_string(retained(&fixture, &pending)).unwrap(),
            "{\"complete\":"
        );
        assert!(!fixture.out("evidence.json").exists());
        assert_eq!(receipt(&fixture)["status"], "UNVALIDATED");
    }
}

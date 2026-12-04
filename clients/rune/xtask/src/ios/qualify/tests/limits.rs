//! Forensic capture under failure: size limits, late native bytes, which
//! failure wins, and trusted versus untrusted path aliases.

use std::fs;
use std::os::fd::AsFd as _;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use super::super::capture::*;
use super::super::diagnostics::sha256;
use super::super::supervise;
use super::capture::*;
use super::{Reply, UDID, error};

#[test]
fn oversized_sparse_sources_rejected_by_fstat_without_any_read() {
    let fixture = inert("");
    let path = fixture.documents().join("rune-qualification.json");
    let file = fs::File::create(&path).unwrap();
    file.set_len(MAX_BYTES as u64 + 1).unwrap();
    // Unreadable: rejection must come from fstat, before any read.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o200)).unwrap();
    let source = directory(&fixture.documents()).unwrap();
    let refused = original_bytes(source.as_fd(), "rune-qualification.json");
    if nix::unistd::geteuid().is_root() {
        return;
    }
    assert_eq!(refused, Err(Refusal::Unsafe)); // An unreadable file is unsafe.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let refused = original_bytes(source.as_fd(), "rune-qualification.json");
    assert_eq!(refused, Err(Refusal::TooLarge));
}

#[test]
fn small_and_exact_boundary_sources_keep_all_bytes_and_correct_hashes() {
    for size in [0, 1, MAX_BYTES] {
        let mut fixture = inert("");
        let data: Vec<u8> = (0..=250_u8).cycle().take(size).collect();
        fs::write(fixture.documents().join("rune-tree.json"), &data).unwrap();
        let receipt = fixture
            .lane
            .preserve_failure_evidence(true)
            .unwrap()
            .unwrap();
        let tree = row(&receipt, "rune-tree.json");
        assert_eq!(
            (tree["status"].as_str(), tree["bytes"].as_u64()),
            (Some("UNVALIDATED"), Some(size as u64))
        );
        assert_eq!(tree["sha256"], sha256(&data));
        assert_eq!(
            fs::read(retained(&fixture, "rune-tree.json")).unwrap(),
            data
        );
    }
}

#[test]
fn growth_after_fstat_hits_bounded_overflow_without_truncation_or_copy() {
    let grown = vec![7; MAX_BYTES + 1];
    assert_eq!(read_bounded(&grown[..]), Err(Refusal::TooLarge));
    assert_eq!(read_bounded(&grown[..MAX_BYTES]).unwrap().len(), MAX_BYTES);
}

#[test]
fn oversized_late_report_keeps_original_failure_other_files_and_owned_delete() {
    let mut fixture = inert("");
    seed_default(&fixture);
    let report = fs::File::create(fixture.documents().join("rune-qualification.json")).unwrap();
    report.set_len(MAX_BYTES as u64 + 1).unwrap();
    let failed = supervise(&mut fixture.lane, host_failure);
    assert_eq!(error(failed), "original host failure");
    let receipt = receipt(&fixture);
    assert_eq!(
        row(&receipt, "rune-qualification.json")["error"],
        SIZE_ERROR
    );
    assert_eq!(
        fs::read(retained(&fixture, "rune-tree.json")).unwrap(),
        TREE
    );
    assert_eq!(fixture.simctl().last().unwrap(), &["delete", UDID]);
}

#[test]
fn actual_collector_late_report_timeout_stays_primary_and_copies_after_shutdown() {
    for prefix in ["", "resume-"] {
        let documents = std::rc::Rc::new(std::cell::RefCell::new(PathBuf::new()));
        let (docs, out) = (documents.clone(), documents.clone());
        let mut fixture = fixture(prefix, move |argv| {
            let docs = docs.borrow();
            if argv[0] == "/bin/ps" {
                // The report lands while liveness is checked, which then stalls.
                seed(&docs, Some(FIRST_FAILURE), Some(TREE));
                return Some(Reply::Stall);
            }
            if argv[..2] == ["simctl", "shutdown"] {
                let late = docs.join("rune-tree.json");
                fs::write(late, "last tree before quiescence").unwrap();
                assert!(!docs.parent().unwrap().join("out").join(DIRECTORY).exists());
            }
            None
        });
        *out.borrow_mut() = fixture.documents();
        let resumed = !prefix.is_empty();
        let failed = supervise(&mut fixture.lane, |lane| {
            lane.collect_report(42, resumed).map(drop)
        });
        assert!(error(failed).contains("stalled"));
        assert!(
            fixture
                .verbs()
                .ends_with(&["shutdown".to_owned(), "delete".to_owned()])
        );
        assert!(!fixture.out("evidence.json").exists());
        assert!(
            !fixture
                .out(&format!("{prefix}rune-qualification.json"))
                .exists()
        );
        let receipt = receipt(&fixture);
        assert_eq!(
            (receipt["status"].as_str(), receipt["quiescent"].as_bool()),
            (Some("UNVALIDATED"), Some(true))
        );
        assert_private_allowlist(&fixture);
        let kept = |name: &str| fs::read(retained(&fixture, &format!("{prefix}{name}"))).unwrap();
        assert_eq!(kept("rune-qualification.json"), FIRST_FAILURE);
        assert_eq!(kept("rune-tree.json"), b"last tree before quiescence");
        assert_eq!(kept("rune-probe-state.json"), PROBE_STATE);
    }
}

#[test]
fn missing_malformed_failure_and_missing_tree_never_become_success() {
    type Bytes<'a> = Option<&'a [u8]>;
    let valid = super::valid_report().to_string().into_bytes();
    #[rustfmt::skip]
    let cases: [(Bytes<'_>, Bytes<'_>); 5] = [
        (None, None), (Some(b"{malformed"), Some(b"{truncated")), (Some(b"\xffinvalid"), None),
        (Some(FIRST_FAILURE), None), (Some(&valid), None),
    ];
    for (report, tree) in cases {
        let mut fixture = inert("");
        seed(&fixture.documents(), report, tree);
        assert_eq!(
            error(supervise(&mut fixture.lane, host_failure)),
            "original host failure"
        );
        let receipt = receipt(&fixture);
        let status = |present: Option<&[u8]>| {
            if present.is_some() {
                "UNVALIDATED"
            } else {
                "missing"
            }
        };
        assert_eq!(
            row(&receipt, "rune-qualification.json")["status"],
            status(report)
        );
        assert_eq!(row(&receipt, "rune-tree.json")["status"], status(tree));
        if let Some(report) = report {
            assert_eq!(
                fs::read(retained(&fixture, "rune-qualification.json")).unwrap(),
                report
            );
        }
        assert!(!fixture.out("evidence.json").exists());
        assert_private_allowlist(&fixture);
    }
}

#[test]
fn existing_first_failure_is_never_overwritten_by_later_native_bytes() {
    let documents = std::rc::Rc::new(std::cell::RefCell::new(PathBuf::new()));
    let docs = documents.clone();
    let mut fixture = fixture("", move |argv| {
        if argv
            .get(3)
            .is_some_and(|app| app == "com.apple.springboard")
        {
            let later = docs.borrow().join("rune-qualification.json");
            fs::write(later, "{\"later\":\"not first failure\"}").unwrap();
        }
        argv[0].ends_with("ps").then(|| super::alive(argv).unwrap())
    });
    *documents.borrow_mut() = fixture.documents();
    seed_default(&fixture);
    let failed = supervise(&mut fixture.lane, |lane| {
        lane.collect_report(42, false).map(drop)
    });
    assert!(error(failed).contains("SYNTHETIC first native failure"));
    assert_eq!(
        fs::read(fixture.out("rune-qualification.json")).unwrap(),
        FIRST_FAILURE
    );
    let kept = retained(&fixture, "rune-qualification.json");
    assert_eq!(
        fs::read_to_string(&kept).unwrap(),
        "{\"later\":\"not first failure\"}"
    );
    let receipt = fixture.lane.preserve_failure_evidence(true).unwrap();
    fs::write(
        fixture.documents().join("rune-qualification.json"),
        "changed again",
    )
    .unwrap();
    assert_eq!(
        fixture.lane.preserve_failure_evidence(true).unwrap(),
        receipt
    );
    assert_eq!(
        fs::read_to_string(&kept).unwrap(),
        "{\"later\":\"not first failure\"}"
    );
}

#[test]
fn preservation_errors_never_replace_original_host_failure_or_skip_delete() {
    let mut fixture = inert("");
    seed_default(&fixture);
    fs::create_dir(fixture.out(DIRECTORY)).unwrap();
    assert_eq!(
        error(supervise(&mut fixture.lane, host_failure)),
        "original host failure"
    );
    let cleanup = super::read(&fixture.out("cleanup.json"));
    assert!(
        cleanup["errors"]
            .to_string()
            .contains("could not be retained")
    );
    assert_eq!(fixture.simctl().last().unwrap(), &["delete", UDID]);
}

#[test]
fn trusted_output_parent_alias_matches_cli_and_retains_original_bytes() {
    let mut fixture = inert("");
    seed_default(&fixture);
    let alias = fixture.root.join("alias");
    symlink(&fixture.root, &alias).unwrap();
    let mut lane = super::super::lane::Lane::new(
        Path::new("/a"),
        Path::new("/p"),
        &alias.join("out"),
        &alias,
        "quic",
    );
    assert_eq!(lane.out, fixture.lane.out);
    std::mem::swap(&mut lane.out, &mut fixture.lane.out);
    fixture.lane.preserve_failure_evidence(true).unwrap();
    assert_eq!(
        fs::read(retained(&fixture, "rune-qualification.json")).unwrap(),
        FIRST_FAILURE
    );
}

#[test]
fn canonical_output_replaced_by_symlink_after_construction_is_rejected() {
    let mut fixture = inert("");
    seed_default(&fixture);
    let moved = fixture.root.join("moved-out");
    fs::rename(fixture.out(""), &moved).unwrap();
    symlink(&moved, &fixture.lane.out).unwrap();
    assert!(fixture.lane.preserve_failure_evidence(true).is_err());
    assert!(!moved.join(DIRECTORY).exists());
}

#[test]
fn source_container_ancestor_and_leaf_aliases_remain_rejected() {
    for leaf in [true, false] {
        let mut fixture = inert("");
        seed_default(&fixture);
        let alias = fixture.root.join("alias");
        let (target, documents) = if leaf {
            (fixture.documents(), alias.clone())
        } else {
            (fixture.root.clone(), alias.join("documents"))
        };
        symlink(target, &alias).unwrap();
        fixture.lane.documents = Some(documents);
        let receipt = fixture
            .lane
            .preserve_failure_evidence(true)
            .unwrap()
            .unwrap();
        assert!(all_rejected(&receipt), "{leaf}");
        assert!(!retained(&fixture, "rune-qualification.json").exists());
    }
}

use super::*;
use std::io::Write as _;

mod edges;

fn fixture() -> (tempfile::TempDir, InvocationStore) {
    let directory = tempfile::tempdir().expect("private root");
    let store = InvocationStore::open(&directory.path().join("store")).expect("store");
    (directory, store)
}
fn preserved(store: &InvocationStore) -> (InvocationLease, InvocationReceipt) {
    let lease = store.allocate().expect("allocate");
    std::fs::write(lease.path().join("facts"), "same facts").expect("facts");
    let receipt = store
        .preserve(&lease, "host-owned unknown operation 17")
        .expect("preserve");
    (lease, receipt)
}

#[test]
fn clones_pin_same_path_and_last_unpreserved_pin_removes_it() {
    let (_directory, store) = fixture();
    let lease = store.allocate().expect("allocate");
    let clone = lease.clone();
    let path = lease.path().to_owned();
    drop(lease);
    assert!(path.is_dir());
    drop(clone);
    assert!(!path.exists());
    assert!(store.entries().expect("entries").is_empty());
}

#[test]
fn preserve_reopen_and_resolve_require_all_pins_and_keep_other_invocations() {
    let (_directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    let other = store.allocate().expect("other");
    let path = lease.path().to_owned();
    let reopened = store.reopen(&receipt).expect("second independent owner");
    assert_eq!(reopened.path(), path);
    assert_eq!(
        store.resolve(&receipt).expect_err("live").kind(),
        io::ErrorKind::WouldBlock
    );
    drop(lease);
    assert_eq!(
        std::fs::read_to_string(path.join("facts")).expect("same file"),
        "same facts"
    );
    assert_eq!(
        store.resolve(&receipt).expect_err("reopened pin").kind(),
        io::ErrorKind::WouldBlock
    );
    drop(reopened);
    store
        .resolve(&receipt)
        .expect("exact resolved data cleanup");
    assert!(!path.exists());
    assert!(other.path().is_dir());
}

#[test]
fn reopening_initial_record_cannot_let_original_owner_delete_a_live_pin() {
    let (_directory, store) = fixture();
    let first = store.allocate().expect("allocate");
    let record = store
        .entries()
        .expect("entries")
        .remove(0)
        .receipt
        .expect("initial record");
    let recovered = store.reopen(&record).expect("adopt live initial record");
    let path = first.path().to_owned();
    drop(first);
    assert!(path.is_dir());
    drop(recovered);
    assert!(path.is_dir(), "adopted orphan stays explicitly recoverable");
    store
        .resolve(&record)
        .expect("host confirmed no native dispatch");
    assert!(!path.exists());
}

#[test]
fn evidence_cas_and_foreign_receipts_cannot_release_a_newer_or_other_courier() {
    let (_directory, store) = fixture();
    let (_foreign_directory, foreign) = fixture();
    let (lease, first) = preserved(&store);
    assert!(foreign.preserve(&lease, "foreign").is_err());
    assert!(foreign.resolve(&first).is_err());
    let second = store
        .update(&first, "exact late creation witness")
        .expect("update");
    assert_ne!(first, second);
    assert!(store.update(&first, "stale").is_err());
    drop(lease);
    assert!(store.resolve(&first).is_err());
    assert!(second.invocation_path().is_dir());
    store.resolve(&second).expect("latest receipt");
}

#[test]
fn byte_and_entry_caps_fail_admission_without_evicting_unresolved_readers() {
    let (_directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    assert!(
        store
            .update(&receipt, &"x".repeat(MAX_INVOCATION_EVIDENCE_BYTES + 1))
            .is_err()
    );
    let mut pins = vec![lease];
    for _ in 1..MAX_INVOCATIONS {
        pins.push(store.allocate().expect("within limit"));
    }
    assert!(store.allocate().is_err());
    assert_eq!(
        store.entries().expect("bounded entries").len(),
        MAX_INVOCATIONS
    );
    assert_eq!(
        std::fs::read_to_string(receipt.invocation_path().join("facts")).expect("old reader"),
        "same facts"
    );
    drop(pins);
    assert_eq!(store.entries().expect("unresolved remains").len(), 1);
    store.resolve(&receipt).expect("explicit release");
}

#[test]
fn interrupted_preservation_leaves_old_or_new_recoverable_record_not_auto_cleanup() {
    for stage in [
        filesystem::PublishStage::BeforeRename,
        filesystem::PublishStage::AfterRename,
    ] {
        let (_directory, store) = fixture();
        let lease = store.allocate().expect("allocate");
        let path = lease.path().to_owned();
        filesystem::FAULT.with(|fault| fault.set(Some(stage)));
        assert!(store.preserve(&lease, "captured host operation").is_err());
        drop(lease);
        drop(store);
        let store =
            InvocationStore::open(path.parent().expect("container").parent().expect("root"))
                .expect("restart");
        let receipt = store
            .entries()
            .expect("reachable")
            .remove(0)
            .receipt
            .expect("old or new complete receipt");
        assert_eq!(
            receipt.evidence().is_some(),
            stage == filesystem::PublishStage::AfterRename
        );
        let recovered = store
            .reopen(&receipt)
            .expect("same directory after failed publication");
        assert_eq!(recovered.path(), path);
        drop(recovered);
        store
            .resolve(&receipt)
            .expect("host proved nothing dispatched after Err");
    }
}

#[test]
fn interrupted_resolution_has_reachable_tombstone_even_after_partial_metadata_removal() {
    let (_directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    assert!(
        store.finish_resolved(receipt.id()).is_err(),
        "cannot target active allocation"
    );
    drop(lease);
    filesystem::FAULT.with(|fault| fault.set(Some(filesystem::PublishStage::Resolved)));
    assert!(store.resolve(&receipt).is_err());
    assert!(!receipt.invocation_path().exists());
    let tombstone = store.root.path.join(format!("{RESOLVED}{}", receipt.id()));
    std::fs::remove_file(tombstone.join(RECORD)).expect("simulate interrupted deletion");
    let entry = store.entries().expect("enumerable tombstone").remove(0);
    assert!(entry.resolved && entry.receipt.is_none() && entry.diagnostic.is_some());
    store
        .finish_resolved(&entry.id)
        .expect("resume proven data cleanup");
    assert!(store.entries().expect("empty").is_empty());
}

#[test]
fn corrupt_and_oversized_receipts_are_visible_refusals_not_deletions() {
    for bytes in [
        b"broken json".to_vec(),
        vec![b'x'; MAX_INVOCATION_RECEIPT_BYTES + 1],
    ] {
        let (_directory, store) = fixture();
        let (lease, receipt) = preserved(&store);
        drop(lease);
        std::fs::write(store.root.path.join(receipt.id()).join(RECORD), bytes).expect("corrupt");
        let entry = store.entries().expect("inspect refusal").remove(0);
        assert!(entry.receipt.is_none() && entry.diagnostic.is_some());
        assert!(store.reopen(&receipt).is_err());
        assert!(store.resolve(&receipt).is_err());
        assert!(receipt.invocation_path().join("facts").is_file());
    }
}

#[cfg(unix)]
#[test]
fn symlink_nonregular_and_replaced_nodes_are_refused_without_touching_targets() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    for name in [RECORD, PIN, FILES] {
        let (directory, store) = fixture();
        let (lease, receipt) = preserved(&store);
        drop(lease);
        let source = store.root.path.join(receipt.id()).join(name);
        let saved = source.with_extension("saved");
        std::fs::rename(&source, saved).expect("save real node");
        let target = directory.path().join("unrelated");
        std::fs::write(&target, "not courier data").expect("unrelated file");
        symlink(&target, &source).expect("symlink");
        assert!(store.reopen(&receipt).is_err());
        assert!(store.resolve(&receipt).is_err());
        assert_eq!(
            std::fs::read_to_string(target).expect("target untouched"),
            "not courier data"
        );
    }
    let (_directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    drop(lease);
    let record = store.root.path.join(receipt.id()).join(RECORD);
    std::fs::remove_file(&record).expect("remove record");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&record)
            .status()
            .expect("owned FIFO")
            .success()
    );
    assert!(
        store.resolve(&receipt).is_err(),
        "FIFO admission must not block"
    );
    std::fs::remove_file(&record).expect("remove FIFO");
    std::fs::create_dir(&record).expect("nonregular record");
    assert!(store.resolve(&receipt).is_err());
    std::fs::remove_dir(&record).expect("remove directory");
    let mut file = std::fs::File::create(&record).expect("replacement record");
    file.write_all(b"{}").expect("replacement bytes");
    std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o644))
        .expect("insecure mode");
    assert!(
        store
            .entries()
            .expect("inspect")
            .remove(0)
            .diagnostic
            .is_some()
    );
}

#[test]
fn preserved_path_survives_a_real_process_exit_and_is_reopened_and_resolved() {
    const PROBE: &str = "PHUX_TEST_COURIER_SUBPROCESS_ROOT";
    if let Some(root) = std::env::var_os(PROBE) {
        let store = InvocationStore::open(Path::new(&root)).expect("child store");
        let (_lease, _receipt) = preserved(&store);
        std::process::exit(0); // No Rust destructors: exercise durable publication.
    }
    let (_directory, store) = fixture();
    let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args(["--exact", "invocation::tests::preserved_path_survives_a_real_process_exit_and_is_reopened_and_resolved"])
        .env(PROBE, &store.root.path).output().expect("owned child probe");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt = store
        .entries()
        .expect("restart inspection")
        .remove(0)
        .receipt
        .expect("durable receipt");
    let reopened = store.reopen(&receipt).expect("same directory");
    assert_eq!(
        std::fs::read_to_string(reopened.path().join("facts")).expect("same bytes"),
        "same facts"
    );
    drop(reopened);
    store
        .resolve(&receipt)
        .expect("host-confirmed exact cleanup");
}

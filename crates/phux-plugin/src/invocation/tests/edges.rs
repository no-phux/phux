use super::{fixture, preserved};
use crate::invocation::*;
use std::io::Write as _;
use std::time::{Duration, Instant};

#[test]
fn ephemeral_drop_serializes_pin_upgrade_and_path_deletion_with_all_store_mutations() {
    let (_directory, store) = fixture();
    let lease = store.allocate().expect("allocate");
    let path = lease.path().to_owned();
    let root = store.root.path.clone();
    AFTER_DROP_LOCK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let independent = filesystem::directory(&root).expect("independent root descriptor");
            assert_eq!(
                filesystem::lock(&independent, true)
                    .expect_err("Drop must hold root serialization")
                    .kind(),
                io::ErrorKind::WouldBlock
            );
        }));
    });
    drop(lease);
    assert!(!path.exists());
}

#[test]
fn preservation_by_reopened_owner_revokes_older_owners_auto_cleanup_even_on_publication_error() {
    for interrupted in [false, true] {
        let (_directory, store) = fixture();
        let original = store.allocate().expect("original owner");
        let path = original.path().to_owned();
        let initial = store
            .entries()
            .expect("initial")
            .remove(0)
            .receipt
            .expect("initial record");
        let adopted = store.reopen(&initial).expect("independent owner");
        if interrupted {
            filesystem::FAULT.with(|fault| fault.set(Some(filesystem::PublishStage::BeforeRename)));
        }
        let result = store.preserve(&adopted, "host-owned captured operation");
        assert_eq!(result.is_err(), interrupted);
        drop(adopted);
        drop(original);
        assert!(
            path.is_dir(),
            "an older owner cannot undo a durable handoff"
        );
        let current = store
            .entries()
            .expect("handoff remains reachable")
            .remove(0)
            .receipt
            .expect("old or new record");
        store
            .resolve(&current)
            .expect("host confirmed no remaining native reader");
    }
}

#[test]
fn busy_drop_hands_off_reachable_initial_record_instead_of_freeing_or_forgetting() {
    let (_directory, store) = fixture();
    let lease = store.allocate().expect("allocate");
    let path = lease.path().to_owned();
    let held = store.root.lock().expect("simulate wedged mutation owner");
    drop(lease);
    assert!(
        path.is_dir(),
        "bounded Drop cannot guess cleanup while busy"
    );
    drop(held);
    let record = store
        .entries()
        .expect("reachable initial record")
        .remove(0)
        .receipt
        .expect("initial receipt");
    assert!(record.evidence().is_none());
    store
        .resolve(&record)
        .expect("host proved no outstanding readers");
    assert!(!path.exists());
}

#[test]
fn moved_store_and_replaced_courier_keep_evidence_but_never_substitute_a_new_path() {
    let (directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    drop(lease);
    let moved = directory.path().join("moved-store");
    std::fs::rename(&store.root.path, &moved).expect("operator moved root");
    assert!(store.entries().is_err());
    let moved_store = InvocationStore::open(&moved).expect("inspect moved metadata");
    let entry = moved_store.entries().expect("inspection").remove(0);
    assert!(entry.diagnostic.is_some());
    let old = entry
        .receipt
        .expect("original evidence remains inspectable");
    assert_eq!(old.invocation_path(), receipt.invocation_path());
    assert!(moved_store.reopen(&old).is_err());
    assert!(moved_store.resolve(&old).is_err());

    let (_directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    drop(lease);
    let path = receipt.invocation_path();
    std::fs::rename(&path, path.with_extension("original")).expect("move old files");
    filesystem::make_directory(&path).expect("replace directory");
    let entry = store.entries().expect("inspect replacement").remove(0);
    assert!(entry.receipt.is_some() && entry.diagnostic.is_some());
    assert!(store.resolve(&receipt).is_err());
    assert!(path.with_extension("original").join("facts").is_file());
}

#[test]
fn actual_read_bound_survives_growth_after_descriptor_metadata() {
    let (_directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    drop(lease);
    let path = store.root.path.join(receipt.id()).join(RECORD);
    filesystem::AFTER_READ_METADATA.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            std::fs::OpenOptions::new()
                .append(true)
                .open(path)
                .expect("grow opened record")
                .write_all(&vec![b'x'; MAX_INVOCATION_RECEIPT_BYTES])
                .expect("growth");
        }));
    });
    let entry = store.entries().expect("bounded diagnostic").remove(0);
    assert!(entry.receipt.is_none());
    assert!(
        entry
            .diagnostic
            .expect("growth refusal")
            .contains("byte limit")
    );
    assert_eq!(
        filesystem::READ_BYTES.with(std::cell::Cell::get),
        MAX_INVOCATION_RECEIPT_BYTES + 1
    );
}

#[test]
fn repeated_interrupted_publication_has_one_bounded_staging_slot_and_recovers() {
    let (_directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    let container = store.root.path.join(receipt.id());
    for _ in 0..5 {
        filesystem::FAULT.with(|fault| fault.set(Some(filesystem::PublishStage::BeforeRename)));
        assert!(store.update(&receipt, "late creation evidence").is_err());
        assert_eq!(
            std::fs::read_dir(&container)
                .expect("bounded metadata inventory")
                .count(),
            5
        );
        assert!(
            std::fs::metadata(container.join("receipt.next"))
                .expect("one staged record")
                .len()
                <= MAX_INVOCATION_RECEIPT_BYTES as u64
        );
    }
    let next = store
        .update(&receipt, "late creation evidence")
        .expect("recover staging");
    assert_eq!(std::fs::read_dir(&container).expect("inventory").count(), 4);
    drop(lease);
    store.resolve(&next).expect("confirmed retirement");
}

#[test]
fn kernel_pin_blocks_resolution_until_another_process_releases() {
    const PROBE: &str = "PHUX_TEST_COURIER_PIN_PROBE";
    if let Some(root) = std::env::var_os(PROBE) {
        let store = InvocationStore::open(Path::new(&root)).expect("child store");
        let receipt = store
            .entries()
            .expect("child inspection")
            .remove(0)
            .receipt
            .expect("child receipt");
        let pin = store.reopen(&receipt).expect("child shared kernel pin");
        let owner = store.root.path.parent().expect("fixture parent");
        std::fs::write(owner.join("pinned"), b"ready").expect("pin witness");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !owner.join("release").exists() {
            assert!(Instant::now() < deadline, "parent must release child probe");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(pin);
        return;
    }
    let (_directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    drop(lease);
    let mut child = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "invocation::tests::edges::kernel_pin_blocks_resolution_until_another_process_releases",
        ])
        .env(PROBE, &store.root.path)
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("owned child probe");
    let owner = store.root.path.parent().expect("fixture parent");
    let deadline = Instant::now() + Duration::from_secs(3);
    while !owner.join("pinned").exists() {
        assert!(Instant::now() < deadline, "child must acquire pin");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        store
            .resolve(&receipt)
            .expect_err("cross-process pin")
            .kind(),
        io::ErrorKind::WouldBlock
    );
    std::fs::write(owner.join("release"), b"release").expect("release owned child");
    assert!(child.wait().expect("reap own child probe").success());
    store.resolve(&receipt).expect("all kernel pins retired");
}

#[test]
fn store_root_symlinks_and_directory_replacement_do_not_admit_or_delete() {
    use std::os::unix::fs::symlink;
    let (directory, store) = fixture();
    let alias = directory.path().join("alias");
    symlink(&store.root.path, &alias).expect("root alias");
    assert!(InvocationStore::open(&alias).is_err());
    let (lease, receipt) = preserved(&store);
    drop(lease);
    let container = store.root.path.join(receipt.id());
    std::fs::rename(&container, container.with_extension("original")).expect("save directory");
    filesystem::make_directory(&container).expect("replacement");
    assert!(store.resolve(&receipt).is_err());
    assert!(
        container
            .with_extension("original")
            .join(FILES)
            .join("facts")
            .is_file()
    );
}

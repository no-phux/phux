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
                filesystem::lock_root(&independent)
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

#[test]
fn store_busy_and_live_pin_refusals_report_distinct_reasons_without_waiting_on_pins() {
    let (_directory, holder) = fixture();
    let caller = InvocationStore::open(&holder.root.path).expect("independent store");

    let held = holder.root.lock().expect("hold root");
    let busy = caller
        .root
        .lock_within(Duration::ZERO)
        .err()
        .expect("contended root must refuse");
    assert_eq!(busy.kind(), io::ErrorKind::WouldBlock);
    assert!(busy.to_string().contains("invocation store busy"), "{busy}");
    assert!(!busy.to_string().contains("live pins"), "{busy}");
    drop(held);

    let (lease, receipt) = preserved(&holder);
    let started = Instant::now();
    let pinned = caller
        .resolve(&receipt)
        .expect_err("live pin must refuse immediately");
    assert_eq!(pinned.kind(), io::ErrorKind::WouldBlock);
    assert!(
        pinned.to_string().contains("live pins"),
        "pin refusal must stay distinguishable from store contention: {pinned}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "live pin refusal must not wait on transaction lock backoff: {:?}",
        started.elapsed()
    );
    drop(lease);
    caller.resolve(&receipt).expect("resolve once unpinned");
}

#[test]
fn store_allocation_waits_for_contended_owner_causally_and_succeeds() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};

    let (_directory, holder) = fixture();
    let caller = InvocationStore::open(&holder.root.path).expect("independent store");
    let (locked_tx, locked_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let owner = std::thread::spawn(move || {
        let held = holder.root.lock().expect("hold store root");
        locked_tx.send(()).expect("signal locked");
        release_rx.recv().expect("wait for contention");
        drop(held);
    });

    locked_rx
        .recv()
        .expect("root is locked by independent owner");
    let observed_busy = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&observed_busy);
    filesystem::ON_ROOT_LOCK_BUSY.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            seen.store(true, Ordering::SeqCst);
            release_tx.send(()).expect("release busy owner");
        }));
    });
    let lease = caller
        .allocate()
        .expect("allocation must succeed once contending owner releases");
    owner.join().expect("owner thread");
    assert!(
        observed_busy.load(Ordering::SeqCst),
        "allocation must have exercised the contended root-lock retry path"
    );
    let path = lease.path().to_owned();
    assert!(path.is_dir());
    drop(lease);
    assert!(!path.exists());
}

#[test]
fn concurrent_independent_stores_allocate_preserve_and_resolve_without_spurious_busy() {
    use std::collections::BTreeSet;
    use std::sync::{Arc, Barrier};

    let (_directory, store) = fixture();
    let root = store.root.path.clone();
    let workers = 8;
    let barrier = Arc::new(Barrier::new(workers));
    let mut paths = Vec::with_capacity(workers * 2);
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for worker in 0..workers {
            let root = root.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(scope.spawn(move || {
                let local = InvocationStore::open(&root).expect("independent store");
                barrier.wait();
                let ephemeral = local.allocate().expect("ephemeral allocate");
                let durable = local.allocate().expect("durable allocate");
                let ephemeral_path = ephemeral.path().to_owned();
                let durable_path = durable.path().to_owned();
                let receipt = local
                    .preserve(&durable, &format!("worker={worker}"))
                    .expect("preserve under contention");
                assert!(
                    local
                        .entries()
                        .expect("entries under contention")
                        .iter()
                        .any(|entry| entry.id == receipt.id())
                );
                drop(durable);
                local.resolve(&receipt).expect("resolve under contention");
                assert!(!durable_path.exists());
                barrier.wait();
                drop(ephemeral);
                [ephemeral_path, durable_path]
            }));
        }
        for handle in handles {
            paths.extend(handle.join().expect("worker"));
        }
    });
    let unique: BTreeSet<_> = paths.iter().collect();
    assert_eq!(
        unique.len(),
        workers * 2,
        "every allocation must be distinct"
    );
    assert!(
        store.entries().expect("final entries").is_empty(),
        "every ephemeral and resolved allocation must clean up"
    );
}

#[test]
fn dropping_an_owner_unlocks_its_pin_even_with_a_duplicated_descriptor_while_reopen_stays_pinned() {
    let (_directory, store) = fixture();
    let (lease, receipt) = preserved(&store);
    let reopened = store.reopen(&receipt).expect("independent pin");
    // Simulate a concurrent fork() holding a cloexec duplicate of `lease`'s fd.
    let duplicated = lease.0.pin.try_clone().expect("duplicate pin descriptor");
    drop(lease);
    assert_eq!(
        store
            .resolve(&receipt)
            .expect_err("independent reopened pin must stay locked")
            .kind(),
        io::ErrorKind::WouldBlock
    );
    drop(reopened);
    store
        .resolve(&receipt)
        .expect("explicit unlock releases the dropped owner despite duplicated fd");
    drop(duplicated);
}

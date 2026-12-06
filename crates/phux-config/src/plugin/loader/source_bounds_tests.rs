use super::super::load_plugin_manifest;
use super::tests::package;
use super::*;

struct CountedReader {
    left: usize,
    pulled: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl std::io::Read for CountedReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.left.min(buffer.len());
        buffer[..count].fill(b'x');
        self.left -= count;
        self.pulled
            .fetch_add(count, std::sync::atomic::Ordering::Relaxed);
        Ok(count)
    }
}

#[test]
fn capped_reader_never_consumes_more_than_limit_plus_one() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let cap = usize::try_from(MANIFEST_MAX_BYTES).expect("cap");
    let pulled = Arc::new(AtomicUsize::new(0));
    let reader = CountedReader {
        left: cap + 1000,
        pulled: pulled.clone(),
    };
    let error = read_manifest_string(reader).expect_err("excessive reader");
    assert!(error.to_string().contains("exceeds"));
    assert_eq!(
        pulled.load(Ordering::Relaxed),
        cap + 1,
        "metadata-independent reader must stop at its actual byte bound"
    );
}

#[test]
#[cfg(unix)]
fn valid_symlinked_developer_manifest_remains_supported() {
    let temp = tempfile::tempdir().expect("fixture");
    let root = package(temp.path(), "developer");
    let pointer = temp.path().join("linked.toml");
    std::os::unix::fs::symlink(root.join("phux-plugin.toml"), &pointer).expect("developer link");
    let loaded = load_plugin_manifest(&pointer).expect("valid symlinked manifest");
    assert_eq!(loaded.id, "test.developer");
    assert_eq!(loaded.plugin_root, root);
}

#[test]
#[cfg(unix)]
fn raced_fifo_is_rejected_by_opened_descriptor_without_blocking() {
    let temp = tempfile::tempdir().expect("fixture");
    let root = package(temp.path(), "fifo");
    let path = root.join("phux-plugin.toml");
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let replacement = path.clone();
        BEFORE_OPEN.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                std::fs::remove_file(&replacement)
                    .expect("remove regular leaf after canonicalization");
                nix::unistd::mkfifo(
                    &replacement,
                    nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
                )
                .expect("raced FIFO");
            }));
        });
        let error = load_plugin_manifest(&path).expect_err("FIFO must be refused");
        tx.send(error.to_string())
            .expect("report bounded completion");
    });
    // Same bounded test idiom as config-core's layer/source FIFO regression.
    let error = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("opening a raced FIFO must not wait for a writer");
    worker.join().expect("owned test reader finished");
    assert!(error.contains("not a regular file"), "{error}");
}

#[test]
fn opened_file_size_is_checked_before_any_read() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let temp = tempfile::tempdir().expect("fixture");
    let root = package(temp.path(), "large");
    let path = root.join("phux-plugin.toml");
    let replacement = path.clone();
    BEFORE_OPEN.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            std::fs::write(
                replacement,
                "x".repeat(usize::try_from(MANIFEST_MAX_BYTES + 1).expect("cap")),
            )
            .expect("grow before open");
        }));
    });
    let reached_read = Arc::new(AtomicBool::new(false));
    let reached = reached_read.clone();
    AFTER_METADATA.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || reached.store(true, Ordering::Relaxed)));
    });
    let error = load_plugin_manifest(&path).expect_err("oversized opened file");
    AFTER_METADATA.with(|slot| {
        slot.borrow_mut().take();
    });
    assert!(error.to_string().contains("exceeds"));
    assert!(
        !reached_read.load(Ordering::Relaxed),
        "fd size rejection must precede reading"
    );
}

#[test]
fn growth_after_opened_metadata_is_still_read_bounded() {
    let temp = tempfile::tempdir().expect("fixture");
    let root = package(temp.path(), "growing");
    let path = root.join("phux-plugin.toml");
    let growing = path.clone();
    AFTER_METADATA.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            std::fs::write(
                growing,
                "x".repeat(usize::try_from(MANIFEST_MAX_BYTES + 100).expect("cap")),
            )
            .expect("grow after fstat");
        }));
    });
    let error = load_plugin_manifest(&path).expect_err("metadata is not the read bound");
    assert!(error.to_string().contains("exceeds"), "{error}");
}

#[test]
#[cfg(unix)]
fn replacement_after_read_is_refused_with_display_path_diagnostics() {
    let temp = tempfile::tempdir().expect("fixture");
    let a = package(temp.path(), "a");
    let b = package(temp.path(), "b");
    let pointer = temp.path().join("public.toml");
    std::os::unix::fs::symlink(a.join("phux-plugin.toml"), &pointer).expect("public link");
    AFTER_MANIFEST_READ.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            std::fs::rename(a.join("phux-plugin.toml"), a.join("previous.toml"))
                .expect("retain original opened inode");
            std::fs::copy(b.join("phux-plugin.toml"), a.join("phux-plugin.toml"))
                .expect("publish replacement inode");
        }));
    });
    let error = load_plugin_manifest(&pointer)
        .expect_err("observed source replacement")
        .to_string();
    assert!(
        error.contains("public.toml") && error.contains("changed source"),
        "{error}"
    );
    assert!(
        !error.contains("/a/"),
        "diagnostics must keep caller-facing path: {error}"
    );
}

#[test]
#[cfg(unix)]
fn canonical_ancestor_retarget_before_open_is_refused() {
    let temp = tempfile::tempdir().expect("fixture");
    let a = package(temp.path(), "a");
    let b = package(temp.path(), "b");
    let path = a.join("phux-plugin.toml");
    let moved = temp.path().join("old-a");
    BEFORE_OPEN.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            std::fs::rename(&a, moved).expect("move canonical ancestor");
            std::os::unix::fs::symlink(b, a).expect("retarget canonical ancestor");
        }));
    });
    let error = load_plugin_manifest(&path).expect_err("changed canonical root");
    assert!(error.to_string().contains("changed source"), "{error}");
}

#[test]
#[cfg(unix)]
fn new_leaf_symlink_after_canonicalization_is_not_followed() {
    let temp = tempfile::tempdir().expect("fixture");
    let a = package(temp.path(), "a");
    let b = package(temp.path(), "b");
    let path = a.join("phux-plugin.toml");
    let leaf = path.clone();
    BEFORE_OPEN.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            std::fs::rename(&leaf, a.join("previous.toml")).expect("preserve original leaf");
            std::os::unix::fs::symlink(b.join("phux-plugin.toml"), leaf).expect("new leaf symlink");
        }));
    });
    assert!(
        matches!(load_plugin_manifest(&path), Err(PluginManifestError::Io(_))),
        "no-follow must reject the raced symlink at open"
    );
}

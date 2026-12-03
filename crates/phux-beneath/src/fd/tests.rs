//! Adversarial walks and the property that a path cannot leave the root.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::fd::{AsFd, AsRawFd};
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "ios"))]
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use proptest::prelude::*;

use phux_protocol::share::path::{SharePath, relative};

use std::os::unix::fs::PermissionsExt;

use super::stage::stage_in_parent;
use super::sweep::{self, sweep_orphan_temps};
use super::write::{fail_dir_fsync, fail_file_fsync, stage_without_publish};
use super::{open_file, open_nofollow_absolute, write_file};
use crate::ErrorKind;

static N: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    root: PathBuf,
    canary: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("phux-beneath-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("share")).unwrap();
        // macOS spells its temp directory through the /var symlink.
        let dir = dir.canonicalize().unwrap();
        let canary = dir.join("canary");
        fs::write(&canary, b"canary").unwrap();
        Self {
            root: dir.join("share"),
            canary,
        }
    }

    fn canary_intact(&self) {
        assert_eq!(fs::read(&self.canary).unwrap(), b"canary");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(parent) = self.root.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }
}

#[test]
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "ios"))]
fn descriptor_stat_preserves_modification_nanoseconds() {
    let scratch = Scratch::new();
    let file = fs::File::create(scratch.root.join("timestamp")).unwrap();
    let modified = std::time::UNIX_EPOCH + std::time::Duration::new(1_700_000_000, 123_456_789);
    file.set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let metadata = file.metadata().unwrap();
    let stat = super::stat_fd(file.as_fd()).unwrap();
    assert_eq!(metadata.mtime_nsec(), 123_456_789);
    assert_eq!(stat.mtime, metadata.mtime());
    assert_eq!(stat.mtime_nsec, metadata.mtime_nsec());
}

#[test]
fn lexical_refusals_match_the_walk() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    for path in ["../canary", "/etc/passwd", "a//b", "a/./b", "a/", "a/\0b"] {
        assert!(relative(path).is_err(), "{path}");
        scratch.canary_intact();
        let _ = root.as_fd();
    }
    let long = format!("a/{}", "b".repeat(5000));
    assert!(relative(&long).is_err());
}

#[test]
fn a_symlink_at_each_component_is_refused() {
    let scratch = Scratch::new();
    let outside = scratch.root.parent().unwrap().join("out");
    fs::create_dir_all(outside.join("nested")).unwrap();
    fs::write(outside.join("nested/secret"), b"secret").unwrap();
    symlink(&outside, scratch.root.join("link")).unwrap();
    fs::create_dir(scratch.root.join("real")).unwrap();
    symlink(outside.join("nested"), scratch.root.join("real/link")).unwrap();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    for path in ["link/nested/secret", "real/link/secret"] {
        let rel = relative(path).unwrap();
        let error = open_file(scratch.root.as_path(), &rel).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Symlink, "{path}");
        let _ = write_file(root.as_fd(), &rel, b"nope", false).unwrap_err();
    }
    scratch.canary_intact();
    assert!(!outside.join("nested/nope").exists());
}

#[test]
fn a_symlink_swapped_in_after_the_check_is_refused() {
    let scratch = Scratch::new();
    let outside = scratch.root.parent().unwrap().join("swapped");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret"), b"secret").unwrap();
    fs::create_dir(scratch.root.join("dir")).unwrap();
    fs::write(scratch.root.join("dir/file"), b"inside").unwrap();
    let rel = relative("dir/file").unwrap();
    fs::remove_dir_all(scratch.root.join("dir")).unwrap();
    symlink(&outside, scratch.root.join("dir")).unwrap();
    let error = open_file(&scratch.root, &rel).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Symlink);
    scratch.canary_intact();
    assert_eq!(fs::read(outside.join("secret")).unwrap(), b"secret");
}

#[test]
fn a_fifo_and_a_hard_link_are_refused_for_writes() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let file = relative("note").unwrap();
    write_file(root.as_fd(), &file, b"old", false).unwrap();
    fs::hard_link(scratch.root.join("note"), scratch.root.join("alias")).unwrap();
    let error = write_file(root.as_fd(), &file, b"new", false).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::HardLink);
    assert_eq!(fs::read(scratch.root.join("note")).unwrap(), b"old");
    assert_eq!(fs::read(scratch.root.join("alias")).unwrap(), b"old");

    let fifo = scratch.root.join("pipe");
    let c_path =
        std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(fifo.as_os_str())).unwrap();
    // SAFETY: `c_path` is NUL-terminated.
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o644) };
    assert_eq!(rc, 0, "{}", std::io::Error::last_os_error());
    let pipe = relative("pipe").unwrap();
    let error = write_file(root.as_fd(), &pipe, b"nope", false).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid);
    scratch.canary_intact();
}

#[test]
fn a_kill_before_rename_leaves_the_old_bytes() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let file = relative("note").unwrap();
    write_file(root.as_fd(), &file, b"old", false).unwrap();
    let temp = stage_without_publish(root.as_fd(), &file, b"new").unwrap();
    assert_eq!(fs::read(scratch.root.join("note")).unwrap(), b"old");
    assert_eq!(fs::read(scratch.root.join(&temp)).unwrap(), b"new");
    scratch.canary_intact();
}

#[test]
fn a_later_chunk_extends_the_temporary_file() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let rel = relative("note").unwrap();
    let staged = stage_in_parent(root.as_fd(), &rel).unwrap();
    staged.append_at(0, b"hello").unwrap();
    assert_eq!(staged_bytes(&scratch.root), b"hello");
    staged.append_at(5, b"!!").unwrap();
    assert_eq!(staged_bytes(&scratch.root), b"hello!!");
    assert!(staged.append_at(1, b"x").is_err());
    assert_eq!(staged_bytes(&scratch.root), b"hello!!");
    let written = staged.publish("note", false).unwrap();
    assert_eq!(written.size, 7);
    assert_eq!(fs::read(scratch.root.join("note")).unwrap(), b"hello!!");
    scratch.canary_intact();
}

fn staged_bytes(root: &std::path::Path) -> Vec<u8> {
    let mut found = None;
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(".phux-tmp-") {
            found = Some(fs::read(entry.path()).unwrap());
        }
    }
    found.unwrap()
}

#[test]
fn if_absent_does_not_replace() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let file = relative("note").unwrap();
    write_file(root.as_fd(), &file, b"old", true).unwrap();
    let error = write_file(root.as_fd(), &file, b"new", true).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Exists);
    assert_eq!(fs::read(scratch.root.join("note")).unwrap(), b"old");
}

#[test]
fn replacing_a_file_keeps_its_mode() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let file = relative("note").unwrap();
    write_file(root.as_fd(), &file, b"old", false).unwrap();
    let created = fs::metadata(scratch.root.join("note"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(created, 0o600, "a new file stays 0600");
    fs::set_permissions(scratch.root.join("note"), fs::Permissions::from_mode(0o644)).unwrap();
    write_file(root.as_fd(), &file, b"new", false).unwrap();
    let mode = fs::metadata(scratch.root.join("note"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o644);
    assert_eq!(fs::read(scratch.root.join("note")).unwrap(), b"new");
    let c_path = std::ffi::CString::new(scratch.root.join("note").to_str().unwrap()).unwrap();
    // SAFETY: `c_path` is a live NUL-terminated path; chmod does not retain it.
    assert_eq!(unsafe { libc::chmod(c_path.as_ptr(), 0o4755) }, 0);
    write_file(root.as_fd(), &file, b"setuid", false).unwrap();
    let mode = fs::metadata(scratch.root.join("note"))
        .unwrap()
        .permissions()
        .mode()
        & 0o7777;
    assert_eq!(mode, 0o755);
}

#[test]
fn a_dir_fsync_failure_after_rename_still_publishes() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let file = relative("note").unwrap();
    write_file(root.as_fd(), &file, b"old", false).unwrap();
    fail_dir_fsync(true);
    let written = write_file(root.as_fd(), &file, b"new", false);
    fail_dir_fsync(false);
    assert!(written.is_ok(), "{written:?}");
    assert_eq!(fs::read(scratch.root.join("note")).unwrap(), b"new");
}

#[test]
fn a_dir_fsync_failure_still_fails_stage_without_publish() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let file = relative("note").unwrap();
    fail_dir_fsync(true);
    let staged = stage_without_publish(root.as_fd(), &file, b"new");
    fail_dir_fsync(false);
    assert!(staged.is_err(), "{staged:?}");
}

#[test]
fn a_file_fsync_failure_before_rename_keeps_the_old_bytes() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let file = relative("note").unwrap();
    write_file(root.as_fd(), &file, b"old", false).unwrap();
    fail_file_fsync(true);
    let written = write_file(root.as_fd(), &file, b"new", false);
    fail_file_fsync(false);
    assert!(written.is_err(), "{written:?}");
    assert_eq!(fs::read(scratch.root.join("note")).unwrap(), b"old");
}

#[test]
fn an_orphaned_temp_is_removed_on_open_and_on_write() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let file = relative("note").unwrap();
    write_file(root.as_fd(), &file, b"old", false).unwrap();
    let temp = stage_without_publish(root.as_fd(), &file, b"staged").unwrap();
    assert_eq!(fs::read(scratch.root.join(&temp)).unwrap(), b"staged");
    sweep_orphan_temps(root.as_fd()).unwrap();
    assert!(!scratch.root.join(&temp).exists(), "open sweeps the orphan");

    let temp = stage_without_publish(root.as_fd(), &file, b"again").unwrap();
    write_file(root.as_fd(), &file, b"new", false).unwrap();
    assert!(
        !scratch.root.join(&temp).exists(),
        "a write sweeps the orphan"
    );
    assert_eq!(fs::read(scratch.root.join("note")).unwrap(), b"new");

    let folded = format!(".PHUX-TMP-{}-900", u32::MAX);
    let hfs = format!(".phux-\u{200c}tmp-{}-901", u32::MAX);
    fs::write(scratch.root.join(&folded), b"fold").unwrap();
    fs::write(scratch.root.join(&hfs), b"hfs").unwrap();
    sweep_orphan_temps(root.as_fd()).unwrap();
    assert!(!scratch.root.join(&folded).exists());
    assert!(!scratch.root.join(&hfs).exists());
}

#[test]
fn an_in_flight_temp_and_a_live_pid_are_not_swept() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let live = format!(".phux-tmp-{}-7", std::process::id());
    fs::write(scratch.root.join(&live), b"live").unwrap();
    let guard = sweep::hold(&root, &live);
    sweep_orphan_temps(root.as_fd()).unwrap();
    assert!(scratch.root.join(&live).is_file(), "in flight");
    drop(guard);
    let other = ".phux-tmp-1-1";
    fs::write(scratch.root.join(other), b"init").unwrap();
    sweep_orphan_temps(root.as_fd()).unwrap();
    assert!(!scratch.root.join(&live).exists(), "our orphan goes");
    assert!(
        scratch.root.join(other).is_file(),
        "pid 1 is alive, so its temp stays"
    );
}

#[test]
fn unicode_dotgit_is_refused_before_any_open() {
    for name in [".g\u{200c}it", "\u{feff}.GIT", "git~1"] {
        assert!(
            SharePath::parse(&format!("src/{name}/config")).is_err(),
            "{name}"
        );
    }
}

fn fd_count() -> usize {
    if let Ok(entries) = fs::read_dir("/proc/self/fd") {
        return entries.count();
    }
    // SAFETY: `getdtablesize` and `fcntl(F_GETFD)` only query the process.
    let max = unsafe { libc::getdtablesize() };
    let max = max.clamp(0, 4096);
    (0..max)
        .filter(|fd| {
            // SAFETY: F_GETFD only queries the descriptor; no pointer is passed.
            let flags = unsafe { libc::fcntl(*fd, libc::F_GETFD) };
            flags >= 0
        })
        .count()
}

#[test]
fn ten_thousand_requests_do_not_grow_the_fd_table() {
    let scratch = Scratch::new();
    let root = open_nofollow_absolute(&scratch.root).unwrap();
    let file = relative("note").unwrap();
    write_file(root.as_fd(), &file, b"x", false).unwrap();
    let before = fd_count();
    for _ in 0..10_000 {
        drop(open_file(&scratch.root, &file).unwrap());
        let dir = root.try_clone().unwrap();
        let _ = super::list(dir, 32).unwrap();
    }
    let after = fd_count();
    assert!(
        after <= before + 4,
        "fd count grew from {before} to {after} after 10000 requests"
    );
    scratch.canary_intact();
}

fn arb_steps() -> impl Strategy<Value = Vec<(Vec<String>, usize, u8)>> {
    let part = proptest::string::string_regex("[a-z][a-z0-9]{0,5}").unwrap();
    proptest::collection::vec(
        (proptest::collection::vec(part, 1..4), 0usize..48, 0u8..3u8),
        1..8,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn random_paths_stay_inside_the_root(raw in proptest::collection::vec(any::<u8>(), 0..48)) {
        let raw = String::from_utf8_lossy(&raw).into_owned();
        let scratch = Scratch::new();
        let root = open_nofollow_absolute(&scratch.root).unwrap();
        if let Ok(rel) = relative(&raw) {
            let _ = open_file(&scratch.root, &rel);
            let _ = write_file(root.as_fd(), &rel, b"x", false);
            if let Ok(meta) = fs::metadata(scratch.root.join(rel.as_str())) {
                assert!(meta.is_file() || meta.is_dir());
                let canon = scratch.root.join(rel.as_str()).canonicalize().unwrap();
                assert!(canon.starts_with(scratch.root.canonicalize().unwrap()));
            }
        }
        scratch.canary_intact();
    }

    #[test]
    fn random_sizes_and_orders_stay_inside_the_root(steps in arb_steps()) {
        let scratch = Scratch::new();
        let root = open_nofollow_absolute(&scratch.root).unwrap();
        let root_canon = scratch.root.canonicalize().unwrap();
        for (parts, len, op) in steps {
            let path = parts.join("/");
            let Ok(rel) = relative(&path) else { continue };
            match op {
                0 => {
                    let bytes = vec![b'q'; len];
                    let _ = write_file(root.as_fd(), &rel, &bytes, false);
                }
                1 => {
                    let _ = open_file(&scratch.root, &rel);
                }
                _ => {
                    let parent = rel.parent();
                    let dir = parent.as_ref().map_or_else(
                        || root.try_clone(),
                        |parent| {
                            super::walk(
                                root.as_fd(),
                                parent,
                                libc::O_RDONLY
                                    | libc::O_DIRECTORY
                                    | libc::O_NOFOLLOW
                                    | libc::O_CLOEXEC,
                            )
                            .map_err(|error| std::io::Error::other(error.to_string()))
                        },
                    );
                    if let Ok(dir) = dir {
                        let name = std::ffi::CString::new(rel.file_name()).unwrap();
                        // SAFETY: `name` is NUL-terminated and `dir` is an open directory.
                        unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) };
                    }
                }
            }
            if let Ok(meta) = fs::symlink_metadata(scratch.root.join(rel.as_str())) {
                if meta.file_type().is_symlink() {
                    continue;
                }
                if let Ok(canon) = scratch.root.join(rel.as_str()).canonicalize() {
                    assert!(canon.starts_with(&root_canon), "{canon:?}");
                }
            }
        }
        scratch.canary_intact();
    }
}

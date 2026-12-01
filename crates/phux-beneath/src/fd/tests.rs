//! Adversarial walks and the property that a path cannot leave the root.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::fd::AsFd;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use proptest::prelude::*;

use phux_protocol::share::path::{SharePath, relative};

use super::write::{stage_in_parent, stage_without_publish};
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
fn unicode_dotgit_is_refused_before_any_open() {
    for name in [".g\u{200c}it", "\u{feff}.GIT", "git~1"] {
        assert!(
            SharePath::parse(&format!("src/{name}/config")).is_err(),
            "{name}"
        );
    }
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
}

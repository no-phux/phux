//! Putting a backup back, what a restored store then is, and what an empty
//! log means.

use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use phux_core::block::{Alias, CreatorName, Model, Op, Rows};
use phux_core::{SessionKey, Stamp};
use phux_server::org_store::v2::{Beside, Error, Seed, Store, Whose};

use crate::server::{Server, busy_and, plain};
use crate::support::{copy, end, files, raw, register, stays_mended, work};

fn mode(path: &Path) -> String {
    raw(path)
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap()
}

/// A backup, and the store it is of after more was done.
fn moved_on() -> (Server, std::path::PathBuf, Model) {
    let mut server = busy_and(false);
    let backup = server.store.snapshot("before").unwrap();
    let was = server.host.model.clone();
    let session = work(&server.host.model);
    for n in 0..5 {
        let name = format!("later {n}");
        server.ok(Op::SessionRename { session, name });
    }
    (server, backup, was)
}

/// All of a model but the next number, which skips ahead in a restored one.
fn records(model: &Model) -> Rows {
    let mut rows = model.clone().into_rows();
    rows.next_alias = Alias(0);
    rows
}

/// A backup is one plain file. The store it becomes must not stay in the mode
/// where one reader from outside stops every commit.
#[test]
fn a_restored_store_commits_beside_a_reader() {
    let (mut server, backup, was) = moved_on();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    std::fs::copy(&backup, &path).unwrap();
    assert_eq!(mode(&path), "delete");
    let mut opened = Store::open(&path, server.now()).unwrap();
    assert_eq!(opened.model, was);
    assert!(!opened.mended);
    assert_eq!(mode(&path), "wal");
    let reader = raw(&path);
    reader.execute_batch("BEGIN").unwrap();
    let count = "SELECT COUNT(*) FROM blocks";
    let _: i64 = reader.query_row(count, [], |row| row.get(0)).unwrap();
    server.host.model = was;
    let session = work(&server.host.model);
    let name = "beside".to_owned();
    let done = server.host.ok(Op::SessionRename { session, name });
    let next = opened.journal_seq + 1;
    let commit = opened
        .store
        .commit(&done.transition, &Beside::default(), next, server.now());
    commit.unwrap();
    // From now on losing its log is noticed, as for any other store.
    let (_dir, copied) = copy(&path);
    std::fs::remove_file(end(&copied, "-wal")).unwrap();
    let lost = Store::open(&copied, server.now()).unwrap();
    assert_eq!(lost.unseen[0].table, "log");
}

/// Such a store is read twice, and what the first reading put right is said.
#[test]
fn a_restored_store_says_what_was_damaged_in_it() {
    let (server, backup, was) = moved_on();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    std::fs::copy(&backup, &path).unwrap();
    let damage = "UPDATE blocks SET alias = 900 WHERE rowid = 1";
    assert_eq!(raw(&path).execute(damage, []).unwrap(), 1);
    let opened = Store::open(&path, server.now()).unwrap();
    assert_eq!(opened.model, was);
    assert!(opened.mended);
    assert_eq!(opened.unseen.len(), 1);
}

/// Copying the backup over a damaged store leaves the old log beside it.
#[test]
fn a_backup_takes_the_place_of_a_damaged_store_and_all_of_it_is_kept() {
    let (server, backup, was) = moved_on();
    let (dir, path) = copy(&server.path());
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[4096..].fill(0x5a);
    std::fs::write(&path, bytes).unwrap();
    let old = [path.clone(), end(&path, "-wal")].map(|file| std::fs::read(file).unwrap());

    let copies = dir.path().join("backups/v2.sqlite3");
    std::fs::create_dir_all(&copies).unwrap();
    let backup_here = copies.join("before.sqlite3");
    std::fs::copy(&backup, &backup_here).unwrap();
    let refused = Store::open(&path, server.now()).unwrap_err().to_string();
    assert!(refused.contains("Store::restore"), "{refused}");
    assert!(refused.contains("before.sqlite3"), "{refused}");

    let aside = Store::restore(&path, &backup_here, Whose::ThisHost, server.now()).unwrap();
    let kept: Vec<_> = aside.iter().map(|at| std::fs::read(at).unwrap()).collect();
    assert_eq!(kept[..2], old);
    assert_eq!(
        std::fs::read(&backup_here).unwrap(),
        std::fs::read(&backup).unwrap()
    );
    let opened = Store::open(&path, server.now()).unwrap();
    assert_eq!(records(&opened.model), records(&was));
    assert!(!opened.mended, "{:?}", opened.unseen);
    drop(opened);
    let left = files(dir.path());
    let left = left
        .keys()
        .filter(|at| at.to_str().unwrap().contains("restoring"));
    assert_eq!(left.count(), 0);
}

/// What was given out after the backup was taken is not given out again.
#[test]
fn a_restored_store_repeats_no_number_and_no_generation() {
    let mut server = busy_and(false);
    let backup = server.store.snapshot("before").unwrap();
    let known: CreatorName = crate::host::LOCAL.parse().unwrap();
    let new: CreatorName = "acme.later".parse().unwrap();
    let none = BTreeSet::new();
    let given = [&known, &new].map(|name| register(&mut server.store, name, 5, &none));
    let session = work(&server.host.model);
    let block = server.block(plain(), crate::host::new_tab(session));
    let number = server.host.model.block(block).unwrap().alias;
    let (_dir, path) = copy(&server.path());
    Store::restore(&path, &backup, Whose::ThisHost, server.now()).unwrap();
    let mut opened = Store::open(&path, server.now()).unwrap();
    assert!(opened.model.next_alias() > number);
    for (name, given) in [&known, &new].into_iter().zip(given) {
        let next = register(&mut opened.store, name, 6, &none);
        assert!(next > given, "{name}: {next} after {given}");
    }
}

/// The first of the files that were put aside is a store like any other.
#[test]
fn a_restore_can_be_undone_with_what_it_put_aside() {
    let (server, backup, was) = moved_on();
    let (_dir, path) = copy(&server.path());
    let aside = Store::restore(&path, &backup, Whose::ThisHost, server.now()).unwrap();
    assert!(aside.len() > 1, "{aside:?}");
    let restored = Store::open(&path, server.now()).unwrap();
    assert_eq!(records(&restored.model), records(&was));
    drop(restored);
    let before: Vec<_> = aside.iter().map(|at| std::fs::read(at).unwrap()).collect();
    Store::restore(&path, &aside[0], Whose::ThisHost, server.now()).unwrap();
    let after: Vec<_> = aside.iter().map(|at| std::fs::read(at).unwrap()).collect();
    assert_eq!(before, after);
    let undone = Store::open(&path, server.now()).unwrap();
    assert!(!undone.mended, "{:?}", undone.unseen);
    assert_eq!(records(&undone.model), records(&server.host.model));
}

/// Whoever opens the store after a restore that was cut short writes to it.
#[test]
fn what_was_put_aside_is_nobodys_to_change() {
    let (server, backup, _) = moved_on();
    let (_dir, path) = copy(&server.path());
    let old = path.metadata().unwrap().ino();
    let aside = Store::restore(&path, &backup, Whose::ThisHost, server.now()).unwrap();
    for file in &aside {
        let kept = file.metadata().unwrap();
        assert_ne!(kept.ino(), old);
        assert_eq!(kept.nlink(), 1);
        assert_eq!(kept.mode() & 0o777, 0o600);
    }
}

#[test]
fn a_store_of_another_host_is_put_here_only_when_asked_for() {
    let (server, ..) = moved_on();
    let (dir, path) = copy(&server.path());
    let other = tempfile::tempdir().unwrap();
    let theirs = other.path().join("v2.sqlite3");
    let host = crate::support::FAR;
    let model = Model::new(host, SessionKey::from_bytes([5; 16]), Stamp(1));
    drop(Store::create(&theirs, &Seed::new(model.into_rows()), Stamp(1)).unwrap());
    std::fs::write(end(&path, ".lock"), "").unwrap();
    let before = files(dir.path());
    let error = Store::restore(&path, &theirs, Whose::ThisHost, server.now()).unwrap_err();
    assert!(
        matches!(&error, Error::OtherHost(at) if *at == theirs),
        "{error:?}"
    );
    assert_eq!(files(dir.path()), before);
    Store::restore(&path, &theirs, Whose::Any, server.now()).unwrap();
    assert_eq!(Store::open(&path, server.now()).unwrap().model.host(), host);
}

/// One that can't be used changes nothing, and neither does a store in use.
#[test]
fn a_bad_backup_leaves_everything_as_it_was() {
    let (server, backup, _) = moved_on();
    let (dir, path) = copy(&server.path());
    let bad = dir.path().join("bad.sqlite3");
    let other = dir.path().join("other.sqlite3");
    std::fs::copy(&backup, &bad).unwrap();
    let mut bytes = std::fs::read(&bad).unwrap();
    bytes[4096..].fill(0x5a);
    std::fs::write(&bad, bytes).unwrap();
    std::fs::write(&other, "not a store at all").unwrap();
    std::fs::write(dir.path().join("v2.sqlite3.lock"), "").unwrap();
    let before = files(dir.path());
    for from in [&bad, &other, &dir.path().join("nothing.sqlite3")] {
        let error = Store::restore(&path, from, Whose::ThisHost, server.now()).unwrap_err();
        assert!(
            matches!(&error, Error::BadBackup { backup, .. } if backup == from),
            "{error:?}"
        );
        assert_eq!(files(dir.path()), before);
    }
    let used = Store::restore(&server.path(), &backup, Whose::ThisHost, server.now()).unwrap_err();
    assert!(matches!(used, Error::InUse(_)), "{used:?}");
}

/// The store itself is gone; what is left of it still moves aside. A second
/// restore in the same moment takes nothing over.
#[test]
fn a_restore_needs_no_store_and_never_writes_over_what_it_kept() {
    let (server, backup, was) = moved_on();
    let (dir, path) = copy(&server.path());
    std::fs::remove_file(&path).unwrap();
    let now = server.now();
    let first = Store::restore(&path, &backup, Whose::ThisHost, now).unwrap();
    assert_eq!(first.len(), 1, "{first:?}");
    let second = Store::restore(&path, &backup, Whose::ThisHost, now).unwrap();
    assert!(second.iter().all(|at| !first.contains(at)));
    let opened = Store::open(&path, now).unwrap();
    assert_eq!(records(&opened.model), records(&was));
    drop(dir);
}

/// The store says a log follows, and the one there holds nothing.
#[test]
fn an_emptied_log_may_have_held_something() {
    let (mut server, ..) = moved_on();
    let (_dir, path) = copy(&server.path());
    let now = server.now();
    // As after a start: folded in, and then written to.
    let mut opened = Store::open(&path, now).unwrap();
    let session = opened.model.tabs().next().unwrap().session;
    let host = &mut server.host;
    host.model = opened.model.clone();
    let name = "after".to_owned();
    let done = host.ok(Op::SessionRename { session, name });
    let next = opened.journal_seq + 1;
    let beside = Beside::default();
    let commit = opened.store.commit(&done.transition, &beside, next, now);
    commit.unwrap();
    for left in [0, 32] {
        let (_dir, copied) = copy(&path);
        let log = end(&copied, "-wal");
        let bytes = std::fs::read(&log).unwrap();
        std::fs::write(&log, &bytes[..left]).unwrap();
        let again = Store::open(&copied, now).unwrap();
        assert_eq!(again.unseen.len(), 1, "{left}");
        assert_eq!(again.unseen[0].table, "log");
        assert!(again.unseen[0].reason.contains("may be missing"));
        assert!(again.model.next_alias() > host.model.next_alias());
        assert!(!stays_mended(again, &copied, now), "{left}");
    }
    // Whole, stopped cleanly, or only just made: nothing to say.
    let (_dir, copied) = copy(&path);
    for _ in 0..2 {
        assert!(!Store::open(&copied, now).unwrap().mended);
    }
}

/// SQLite itself only says "disk I/O error".
#[test]
#[cfg(target_os = "macos")]
#[ignore = "mounts a small disk image; run by hand"]
fn a_full_disk_is_called_one() {
    let server = busy_and(false);
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let done = std::process::Command::new("hdiutil").args(args).output();
        let done = done.unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    let (image, disk) = (dir.path().join("full.dmg"), dir.path().join("disk"));
    let (image, at) = (image.to_str().unwrap(), disk.to_str().unwrap());
    run(&["create", "-quiet", "-size", "8m", "-fs", "HFS+", image]);
    let _detach = Detach(at);
    run(&["attach", "-quiet", "-nobrowse", "-mountpoint", at, image]);
    let path = crate::support::crashed(&server.path(), &disk);
    drop(std::fs::remove_file(end(&path, "-shm")));
    std::fs::write(end(&path, ".lock"), "").unwrap();
    let mut filler = std::fs::File::create(disk.join("filler")).unwrap();
    for size in [65_536, 4096, 512, 1] {
        while std::io::Write::write(&mut filler, &vec![1; size]).is_ok_and(|n| n > 0) {}
    }
    let before = std::fs::read(&path).unwrap();
    let full = Store::open(&path, server.now()).unwrap_err();
    assert!(matches!(full, Error::Full(_)), "{full:?}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // Enough to open it, and not for a second store beside it.
    let size = filler.metadata().unwrap().len();
    filler.set_len(size - 1_100_000).unwrap();
    let backup = server.store.snapshot("full").unwrap();
    let full = Store::restore(&path, &backup, Whose::ThisHost, server.now()).unwrap_err();
    assert!(matches!(full, Error::Full(_)), "{full:?}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(
        std::fs::read_dir(&disk)
            .unwrap()
            .filter(|at| {
                at.as_ref()
                    .unwrap()
                    .file_name()
                    .to_str()
                    .unwrap()
                    .contains("restoring")
            })
            .count(),
        0
    );
    drop(filler);
    std::fs::remove_file(disk.join("filler")).unwrap();
    let after = Store::open(&path, server.now()).unwrap();
    assert_eq!(after.model, server.host.model);
}

/// Takes the disk image away again, also after a failure.
#[cfg(target_os = "macos")]
struct Detach<'a>(&'a str);

#[cfg(target_os = "macos")]
impl Drop for Detach<'_> {
    fn drop(&mut self) {
        let args = ["detach", "-quiet", "-force", self.0];
        drop(std::process::Command::new("hdiutil").args(args).status());
    }
}

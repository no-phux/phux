use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use phux_core::block::{HostKey, Model, Transition};
use phux_core::{SessionKey, Stamp};

use super::{EVERY, copy_each_day, is_kept_up, set_aside};
use crate::org_store::v2::{Beside, Error, Seed, Store, backups};

type Checked = Result<(), Box<dyn std::error::Error>>;

fn store(path: &Path) -> Result<Store, Box<dyn std::error::Error>> {
    let (host, intake) = (
        HostKey::from_bytes([1; 16]),
        SessionKey::from_bytes([2; 16]),
    );
    let seed = Seed::new(Model::new(host, intake, Stamp(1)).into_rows());
    Ok(Store::create(path, &seed, Stamp(1))?)
}

/// As if the copy had been made that long ago.
fn age(copy: &Path, by: Duration) -> Checked {
    let made = SystemTime::now().checked_sub(by).ok_or("no such time")?;
    std::fs::File::options()
        .write(true)
        .open(copy)?
        .set_modified(made)?;
    Ok(())
}

#[test]
fn one_a_day_is_made_and_three_stay() -> Checked {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v2.sqlite3");
    let store = store(&path)?;
    let by_hand = store.snapshot("before")?;
    age(&by_hand, EVERY * 30)?;

    let mut made = Vec::new();
    for day in 0..4 {
        let copy = copy_each_day(&path, SystemTime::now())?.ok_or("none was made")?;
        assert_eq!(copy.metadata()?.permissions().mode() & 0o777, 0o600);
        assert_eq!(copy_each_day(&path, SystemTime::now())?, None, "day {day}");
        made.push(copy);
        for (days, copy) in made.iter().rev().enumerate() {
            if copy.exists() {
                age(copy, EVERY * u32::try_from(days + 1)?)?;
            }
        }
    }
    assert!(!made[0].exists());
    let newest_first: Vec<_> = made[1..].iter().rev().cloned().chain([by_hand]).collect();
    assert_eq!(backups(&path), newest_first);
    Ok(())
}

/// Else the last copy of what was replaced is gone three days later.
#[test]
fn one_that_was_set_aside_stays() -> Checked {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v2.sqlite3");
    let _store = store(&path)?;
    set_aside(&path);
    assert!(!is_kept_up(&path, SystemTime::now()));
    copy_each_day(&path, SystemTime::now())?.ok_or("none was made")?;
    assert!(is_kept_up(&path, SystemTime::now()));
    set_aside(&path);
    for day in 0..4 {
        for copy in backups(&path) {
            age(&copy, EVERY * 2)?;
        }
        assert!(!is_kept_up(&path, SystemTime::now()), "day {day}");
        copy_each_day(&path, SystemTime::now())?.ok_or("none was made")?;
    }
    let names = backups(&path).into_iter().filter_map(|at| {
        let name = at.file_name()?.to_str()?;
        name.starts_with("before-").then_some(())
    });
    assert_eq!((names.count(), backups(&path).len()), (1, 4));
    Ok(())
}

/// Else a computer whose clock once ran a year ahead has none for a year, and
/// goes back to one of those instead of the newest.
#[test]
fn a_copy_from_the_future_does_not_stop_the_next() -> Checked {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v2.sqlite3");
    let _store = store(&path)?;
    let ahead = SystemTime::now() + EVERY * 365;
    for copy in 0..3 {
        let made = copy_each_day(&path, SystemTime::now())?.ok_or("none was made")?;
        std::fs::File::options()
            .write(true)
            .open(made)?
            .set_modified(ahead + Duration::from_secs(copy))?;
    }
    let mut before = None;
    for _ in 0..2 {
        let made = copy_each_day(&path, SystemTime::now())?.ok_or("none was made")?;
        let known: Vec<_> = std::iter::once(&made).chain(&before).cloned().collect();
        assert!(backups(&path).starts_with(&known), "{known:?}");
        age(&made, EVERY)?;
        before = Some(made);
    }
    copy_each_day(&path, SystemTime::now())?.ok_or("none was made")?;
    assert_eq!(copy_each_day(&path, SystemTime::now())?, None);
    Ok(())
}

/// A copy is of one moment: it opens, and holds a commit whole.
///
/// One that a commit falls into is made again, and given up after five times.
/// So each gets three commits, and the last one before it was begun may be in
/// its way too. Then it is left alone, and comes however slow this computer is.
#[test]
fn a_copy_made_between_commits_is_a_whole_state() -> Checked {
    const COPIES: usize = 20;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v2.sqlite3");
    let mut store = store(&path)?;
    let (made, more) = mpsc::channel();
    let copies = std::thread::scope(|scope| -> Result<Vec<_>, Box<dyn std::error::Error>> {
        scope.spawn(|| {
            let made = made;
            for n in 0..COPIES {
                let copy = copy_each_day(&path, SystemTime::now()).map(|copy| {
                    // Else it is the one of today, and there is no other.
                    let to = dir.path().join(format!("copy-{n}.sqlite3"));
                    copy.map(|copy| std::fs::rename(copy, &to).map(|()| to))
                });
                if made.send(copy).is_err() {
                    return;
                }
            }
        });
        let mut copies = Vec::new();
        let mut at = 0;
        while copies.len() < COPIES {
            let mut early = None;
            for _ in 0..3 {
                at += 1;
                store.commit(&Transition::default(), &Beside::default(), at, Stamp(at))?;
                early = more.recv_timeout(Duration::from_millis(5)).ok();
                if early.is_some() {
                    break;
                }
            }
            let copy = early.map_or_else(|| more.recv(), Ok)?;
            copies.push(copy?.ok_or("none was made")??);
        }
        Ok(copies)
    })?;
    let mut before = 0;
    for copy in copies {
        let opened = Store::open(&copy, Stamp(9))?;
        assert!(!opened.mended, "{:?}", opened.unseen);
        assert!(opened.journal_seq >= before, "{}", copy.display());
        before = opened.journal_seq;
    }
    assert!(before > 0, "every copy is of the start");
    Ok(())
}

/// A copy that is still read when the server ends holds up nobody.
#[test]
fn a_store_opens_while_the_one_before_is_still_copied() -> Checked {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v2.sqlite3");
    let mut before = store(&path)?;
    let mut commits = |all: std::ops::RangeInclusive<u64>| -> Result<(), Error> {
        all.into_iter().try_for_each(|at| {
            before.commit(&Transition::default(), &Beside::default(), at, Stamp(at))
        })
    };
    commits(1..=3)?;
    let copies = rusqlite::Connection::open(&path)?;
    copies.execute_batch("BEGIN")?;
    let read = "SELECT count(*) FROM sqlite_schema";
    copies.query_row(read, [], |row| row.get::<_, i64>(0))?;
    commits(4..=5)?;
    drop(before);

    let next = Store::open(&path, Stamp(9))?;
    assert!(!next.mended, "{:?}", next.unseen);
    assert_eq!(next.journal_seq, 5);
    Ok(())
}

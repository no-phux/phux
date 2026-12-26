use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, SystemTime};

use phux_core::block::{HostKey, Model, Transition};
use phux_core::{SessionKey, Stamp};

use super::{EVERY, copy_each_day};
use crate::org_store::v2::{Beside, Seed, Store, backups};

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

/// Else a computer whose clock once ran a year ahead has none for a year.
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
    let made = copy_each_day(&path, SystemTime::now())?.ok_or("none was made")?;
    assert!(made.exists());
    assert_eq!(copy_each_day(&path, SystemTime::now())?, None);
    Ok(())
}

/// A copy is of one moment: it opens, and holds a commit whole.
#[test]
fn a_copy_made_between_commits_is_a_whole_state() -> Checked {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v2.sqlite3");
    let mut store = store(&path)?;
    let (made, more) = mpsc::channel();
    let copies = std::thread::scope(|scope| -> Result<Vec<_>, Box<dyn std::error::Error>> {
        scope.spawn(|| {
            let made = made;
            for n in 0..20 {
                // It may say that the store changed too often, and no more.
                if let Ok(Some(copy)) = copy_each_day(&path, SystemTime::now()) {
                    let to = dir.path().join(format!("copy-{n}.sqlite3"));
                    if std::fs::rename(copy, &to).is_ok() && made.send(to).is_err() {
                        return;
                    }
                }
            }
        });
        let mut copies = Vec::new();
        for at in 1.. {
            store.commit(&Transition::default(), &Beside::default(), at, Stamp(at))?;
            match more.recv_timeout(Duration::from_millis(5)) {
                Ok(copy) => copies.push(copy),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        Ok(copies)
    })?;
    assert!(!copies.is_empty());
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

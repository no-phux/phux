use std::path::{Path, PathBuf};

use phux_core::block::{HostKey, Model, Transition};
use phux_core::{SessionKey, Stamp};

use super::{Whose, With, put_in_place};
use crate::org_store::v2::error::Error;
use crate::org_store::v2::log::beside;
use crate::org_store::v2::{Beside, Seed, Store};

type Checked = Result<(), Box<dyn std::error::Error>>;

/// A store with one commit in its log alone, as a crash leaves it, and a
/// backup from before that.
fn crashed(dir: &Path) -> Result<(PathBuf, PathBuf), Box<dyn std::error::Error>> {
    let (host, intake) = (
        HostKey::from_bytes([1; 16]),
        SessionKey::from_bytes([2; 16]),
    );
    let seed = Seed::new(Model::new(host, intake, Stamp(1)).into_rows());
    let live = dir.join("live/v2.sqlite3");
    std::fs::create_dir_all(dir.join("live"))?;
    let mut store = Store::create(&live, &seed, Stamp(1))?;
    let backup = store.snapshot("before")?;
    store.commit(&Transition::default(), &Beside::default(), 1, Stamp(2))?;
    let path = dir.join("v2.sqlite3");
    for part in ["", "-wal"] {
        std::fs::copy(beside(&live, part), beside(&path, part))?;
    }
    Ok((path, backup))
}

/// Stopped after any step, a store is never missing where one was, and trying
/// again works.
#[test]
fn a_restore_cut_short_never_looks_like_no_store() -> Checked {
    let mut said = Vec::new();
    for steps in 0..=8 {
        let dir = tempfile::tempdir()?;
        let (path, backup) = crashed(dir.path())?;
        let mut left = steps;
        let with = With::Backup(&backup, Whose::ThisHost);
        let kept = put_in_place(&path, with, Stamp(3), &mut || {
            let go_on = left > 0;
            left = usize::saturating_sub(left, 1);
            go_on
        })?;
        match Store::open(&path, Stamp(4)) {
            Ok(opened) => said.push((opened.journal_seq, opened.mended)),
            Err(error) => assert!(matches!(error, Error::Damaged { .. }), "{steps}: {error}"),
        }
        for file in kept.kept {
            assert!(file.exists(), "{steps}: {}", file.display());
        }
        Store::restore(&path, &backup, Whose::ThisHost, Stamp(3))?;
        let opened = Store::open(&path, Stamp(4))?;
        assert_eq!((opened.journal_seq, opened.mended), (0, false), "{steps}");
    }
    // The old store, then without its log and saying so, then the backup.
    assert_eq!(said.first(), Some(&(1, false)));
    assert!(said.contains(&(0, true)), "{said:?}");
    assert_eq!(said.last(), Some(&(0, false)));
    Ok(())
}

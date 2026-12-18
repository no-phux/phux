//! A reservation consumes the launch attempt even if the origin crashes before launch.

use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::{FlockOperation, Mode, OFlags, flock, fsync, open, openat};
use rustix::io::Errno;

const FLAGS: OFlags = OFlags::CLOEXEC
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOCTTY);

pub(super) fn reserve(dir: &Path, id: &str, digest: &[u8; 32]) -> Result<bool, String> {
    let dir = ledger(dir, id, FlockOperation::LockExclusive)?;
    let mut entry = match openat(
        &dir,
        id,
        FLAGS | OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL,
        Mode::RUSR | Mode::WUSR,
    ) {
        Ok(fd) => File::from(fd),
        Err(Errno::EXIST) => return replay(&dir, id, digest).map(|()| false),
        Err(err) => return Err(format!("could not reserve fleet launch: {err}")),
    };
    // Never unlink on failure: an incomplete entry must block future attempts.
    validate_entry(&entry)?;
    entry
        .write_all(digest)
        .map_err(|err| format!("could not write fleet reservation: {err}"))?;
    fsync(&entry)
        .and_then(|()| fsync(&dir))
        .map_err(|err| format!("could not persist fleet reservation: {err}"))?;
    Ok(true)
}

pub(super) fn check(dir: &Path, id: &str, digest: &[u8; 32]) -> Result<(), String> {
    let dir = ledger(dir, id, FlockOperation::LockShared)?;
    replay(&dir, id, digest)
}

fn ledger(path: &Path, id: &str, lock: FlockOperation) -> Result<File, String> {
    if id.len() != 32 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("fleet reservation id must be 32 lowercase hex digits".into());
    }
    // Strip trailing separators and `/.` so NOFOLLOW checks the directory itself.
    let dir = open(
        path.components().as_path(),
        FLAGS | OFlags::RDONLY | OFlags::DIRECTORY,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|err| format!("could not open fleet ledger directory: {err}"))?;
    let meta = dir
        .metadata()
        .map_err(|err| format!("could not inspect fleet ledger: {err}"))?;
    if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o7777 != 0o700 {
        return Err("fleet ledger directory must belong to the current user and be 0700".into());
    }
    // Readers must not see a concurrent creator between exclusive open and sync.
    flock(&dir, lock).map_err(|err| format!("could not lock fleet ledger: {err}"))?;
    Ok(dir)
}

fn validate_entry(entry: &File) -> Result<(), String> {
    let meta = entry
        .metadata()
        .map_err(|err| format!("could not inspect fleet reservation: {err}"))?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o7777 != 0o600
    {
        return Err("unsafe fleet reservation file".into());
    }
    Ok(())
}

fn replay(dir: &File, id: &str, digest: &[u8; 32]) -> Result<(), String> {
    let entry = openat(dir, id, FLAGS | OFlags::RDONLY, Mode::empty())
        .map(File::from)
        .map_err(|err| format!("could not open fleet reservation: {err}"))?;
    validate_entry(&entry)?;
    let mut stored = Vec::new();
    entry
        .take(33)
        .read_to_end(&mut stored)
        .map_err(|err| format!("could not read fleet reservation: {err}"))?;
    if stored.len() != digest.len() {
        return Err("corrupt fleet reservation".into());
    }
    if stored.as_slice() != digest {
        return Err("fleet reservation conflicts with signed work".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::Barrier;

    const ID: &str = "0123456789abcdef0123456789abcdef";
    const DIGEST: [u8; 32] = [42; 32];

    fn private_dir() -> std::io::Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        fs::set_permissions(dir.path(), Permissions::from_mode(0o700))?;
        Ok(dir)
    }

    #[test]
    fn check_never_reserves_and_conflicts_never_replace() -> std::io::Result<()> {
        let dir = private_dir()?;
        let path = dir.path();
        assert!(check(path, ID, &DIGEST).is_err());
        assert_eq!(fs::read_dir(path)?.count(), 0);
        assert_eq!(reserve(path, ID, &DIGEST), Ok(true));
        assert_eq!(path.join(ID).metadata()?.mode() & 0o7777, 0o600);
        assert!(check(path, ID, &[0; 32]).is_err());
        assert!(reserve(path, ID, &[0; 32]).is_err());
        assert_eq!(check(path, ID, &DIGEST), Ok(()));
        assert_eq!(reserve(path, ID, &DIGEST), Ok(false));
        Ok(())
    }

    #[test]
    fn concurrent_replays_have_one_winner() -> std::io::Result<()> {
        let dir = private_dir()?;
        let start = Barrier::new(8);
        std::thread::scope(|scope| {
            let attempts: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        reserve(dir.path(), ID, &DIGEST)
                    })
                })
                .collect();
            let mut winners = 0;
            for attempt in attempts {
                let result = attempt.join().map_err(|_| std::io::Error::other("panic"))?;
                winners += usize::from(result.map_err(std::io::Error::other)?);
            }
            assert_eq!(winners, 1);
            Ok(())
        })
    }

    fn rejected(dir: &Path, id: &str) {
        assert!(check(dir, id, &DIGEST).is_err());
        assert!(reserve(dir, id, &DIGEST).is_err());
    }

    #[test]
    fn requires_private_real_directory_and_canonical_id() -> std::io::Result<()> {
        let dir = private_dir()?;
        let path = dir.path();
        for id in ["", "abc", &ID.to_uppercase(), &ID.replace('a', "/")] {
            rejected(path, id);
        }
        rejected(&path.join("missing"), ID);
        let link = path.join("link");
        symlink(path, &link)?;
        rejected(&link, ID);
        rejected(&link.join("."), ID);
        fs::set_permissions(path, Permissions::from_mode(0o750))?;
        rejected(path, ID);
        assert!(!path.join(ID).exists());
        Ok(())
    }

    #[test]
    fn damaged_entries_stay_consumed() -> std::io::Result<()> {
        let dir = private_dir()?;
        let path = dir.path();
        let entry = path.join(ID);
        assert_eq!(reserve(path, ID, &DIGEST), Ok(true));
        for len in [33, 31, 0] {
            File::options().write(true).open(&entry)?.set_len(len)?;
            rejected(path, ID);
            assert_eq!(entry.metadata()?.len(), len);
        }
        Ok(())
    }

    #[test]
    fn rejects_unsafe_entries() -> std::io::Result<()> {
        let dir = private_dir()?;
        let path = dir.path();
        let entry = path.join(ID);
        assert_eq!(reserve(path, ID, &DIGEST), Ok(true));
        fs::set_permissions(&entry, Permissions::from_mode(0o640))?;
        rejected(path, ID);
        fs::set_permissions(&entry, Permissions::from_mode(0o600))?;
        let alias = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        symlink(&entry, path.join(alias))?;
        rejected(path, alias);
        fs::hard_link(&entry, path.join("hardlink"))?;
        rejected(path, ID);
        let fifo = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        assert!(
            std::process::Command::new("mkfifo")
                .arg(path.join(fifo))
                .status()?
                .success()
        );
        rejected(path, fifo);
        Ok(())
    }
}

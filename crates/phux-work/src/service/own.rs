//! The files that a keeper serves by, and whether they are still its own.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

/// A file by its path, as it was when the keeper made or opened it.
#[derive(Debug)]
pub(super) struct Own {
    path: PathBuf,
    /// None when it was gone at once.
    file: Option<(u64, u64)>,
}

impl Own {
    pub(super) fn at(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            file: file_at(path).ok(),
        }
    }

    /// The one that is open here, which another may have replaced already.
    pub(super) fn open(path: &Path, file: &fs::File) -> io::Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            file: Some(number(&file.metadata()?)),
        })
    }

    /// Whether callers that go to its path still find this file. One that can't
    /// be looked at now counts as there.
    pub(super) fn is_there(&self) -> bool {
        match file_at(&self.path) {
            Ok(file) => Some(file) == self.file,
            Err(err) => !matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ),
        }
    }
}

fn file_at(path: &Path) -> io::Result<(u64, u64)> {
    Ok(number(&fs::symlink_metadata(path)?))
}

fn number(meta: &fs::Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

/// The socket, which goes when its keeper leaves, unless another has the path.
pub(super) struct Socket<'a>(pub(super) &'a Own);

impl Drop for Socket<'_> {
    fn drop(&mut self) {
        if self.0.is_there() {
            let _ = fs::remove_file(&self.0.path);
        }
    }
}

/// `keeper.pid`, which goes too, unless another keeper wrote its own there.
pub(super) struct PidFile {
    path: PathBuf,
    pid: String,
}

impl PidFile {
    pub(super) fn write(store: &Path) -> Option<Self> {
        let path = store.parent()?.join("keeper.pid");
        let pid = std::process::id().to_string();
        fs::write(&path, &pid).ok()?;
        Some(Self { path, pid })
    }
}

impl Drop for PidFile {
    fn drop(&mut self) {
        if fs::read_to_string(&self.path).is_ok_and(|pid| pid == self.pid) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Own;

    #[test]
    fn an_open_file_whose_path_another_has_is_not_there() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("lock");
        let first = std::fs::File::create(&path)?;
        assert!(Own::open(&path, &first)?.is_there());
        std::fs::remove_file(&path)?;
        std::fs::write(&path, "")?;
        assert!(!Own::open(&path, &first)?.is_there());
        Ok(())
    }
}

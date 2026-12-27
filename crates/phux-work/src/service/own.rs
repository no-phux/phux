//! The files that a keeper serves by, and whether they are still its own.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

/// A file by its path, as it was when the keeper made or opened it.
#[derive(Debug)]
pub(super) struct Own {
    path: PathBuf,
    file: (u64, u64),
}

impl Own {
    pub(super) fn at(path: &Path) -> io::Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            file: file_at(path)?,
        })
    }

    /// Whether callers that go to its path still find this file. One that can't
    /// be looked at now counts as there.
    pub(super) fn is_there(&self) -> bool {
        match file_at(&self.path) {
            Ok(file) => file == self.file,
            Err(err) => !matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ),
        }
    }
}

fn file_at(path: &Path) -> io::Result<(u64, u64)> {
    let meta = fs::symlink_metadata(path)?;
    Ok((meta.dev(), meta.ino()))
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

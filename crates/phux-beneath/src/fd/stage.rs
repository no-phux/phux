//! A temporary file later chunks extend, then rename into place.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};

use phux_protocol::share::path::RelPath;

use super::fstat;
use super::write::{
    Written, create_exclusive, existing, fsync_dir, nlink, parent_of, publish, refuse_destination,
    temp_name, unlink_at, written_from,
};
use crate::error::Error;

/// A temporary file in the destination's parent directory, not yet renamed.
///
/// Dropping it unlinks the temporary name. [`StagedWrite::publish`] renames
/// it onto the destination and then does not unlink.
#[derive(Debug)]
pub struct StagedWrite {
    parent: OwnedFd,
    file: OwnedFd,
    temp: String,
    path: String,
    keep: bool,
    /// Keeps a sweep from unlinking this temporary while the upload is live.
    flight: super::sweep::InFlight,
}

impl StagedWrite {
    /// Write `bytes` at `offset`, which must be the current end.
    ///
    /// The call does not read or copy the bytes already in the file, so a
    /// later chunk costs only its own length. A short write is truncated
    /// back to `offset` before the error is returned. [`Self::publish`]
    /// fsyncs the file and renames it.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when `offset` is not the end or the write fails.
    pub fn append_at(&self, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        let end = file_len(self.file.as_fd(), &self.path)?;
        if offset != end {
            return Err(Error::io(
                &self.path,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a staged chunk must extend the temporary file",
                ),
            ));
        }
        if let Err(error) = pwrite_all(self.file.as_fd(), offset, bytes, &self.path) {
            let _ = truncate_to(&self.file, offset);
            return Err(error);
        }
        Ok(())
    }

    /// Fsync the temporary file and rename it onto `dest` in the same directory.
    ///
    /// # Errors
    ///
    /// [`Error::Exists`] when `if_absent` and `dest` is taken,
    /// [`Error::HardLink`] or [`Error::Symlink`] when the destination is not
    /// a regular file with one name, and [`Error::Io`] otherwise.
    pub fn publish(mut self, dest: &str, if_absent: bool) -> Result<Written, Error> {
        let written = self.finish(dest, if_absent);
        if written.is_ok() {
            self.keep = true;
        }
        written
    }

    fn finish(&self, dest: &str, if_absent: bool) -> Result<Written, Error> {
        if let Some(stat) = existing(&self.parent, dest, &self.path)? {
            if if_absent {
                return Err(Error::exists(&self.path));
            }
            refuse_destination(&stat, &self.path)?;
        }
        let file = File::from(
            self.file
                .try_clone()
                .map_err(|error| Error::io(&self.path, error))?,
        );
        file.sync_all()
            .map_err(|error| Error::io(&self.path, error))?;
        if nlink(&fstat(self.file.as_fd()).map_err(|error| Error::io(&self.path, error))?) > 1 {
            return Err(Error::hard_link(&self.path));
        }
        publish(&self.parent, &self.temp, dest, if_absent, &self.path)?;
        fsync_dir(&self.parent, &self.path)?;
        let stat = fstat(self.file.as_fd()).map_err(|error| Error::io(&self.path, error))?;
        Ok(written_from(&stat))
    }
}

impl Drop for StagedWrite {
    fn drop(&mut self) {
        // The guard stays alive through this drop, so a sweep cannot unlink
        // the temporary before we do.
        let _ino = self.flight.directory_ino();
        if !self.keep {
            let _ = unlink_at(&self.parent, &self.temp);
        }
    }
}

/// Create an exclusive temporary file in `rel`'s parent directory.
///
/// The destination is not modified. Missing parent directories are created.
///
/// # Errors
///
/// The same as [`super::write::write_file`] for a path that cannot be opened.
pub fn stage_in_parent(root: BorrowedFd<'_>, rel: &RelPath) -> Result<StagedWrite, Error> {
    let (parent, _) = parent_of(root, rel, true)?;
    let temp = temp_name();
    let file = create_exclusive(&parent, &temp, rel.as_str())?;
    let flight = super::sweep::hold(&parent, &temp);
    Ok(StagedWrite {
        parent,
        file,
        temp,
        path: rel.as_str().to_owned(),
        keep: false,
        flight,
    })
}

fn file_len(fd: BorrowedFd<'_>, path: &str) -> Result<u64, Error> {
    let stat = fstat(fd).map_err(|error| Error::io(path, error))?;
    u64::try_from(stat.st_size).map_err(|_| {
        Error::io(
            path,
            io::Error::new(io::ErrorKind::InvalidData, "staged file length"),
        )
    })
}

fn pwrite_all(
    fd: BorrowedFd<'_>,
    mut offset: u64,
    mut bytes: &[u8],
    path: &str,
) -> Result<(), Error> {
    while !bytes.is_empty() {
        let at = i64::try_from(offset).map_err(|_| {
            Error::io(
                path,
                io::Error::new(io::ErrorKind::InvalidInput, "offset does not fit in off_t"),
            )
        })?;
        // SAFETY: `fd` is open, `bytes` is readable for this call, and
        // `pwrite` does not keep the pointer. The offset is not moved.
        let n = unsafe { libc::pwrite(fd.as_raw_fd(), bytes.as_ptr().cast(), bytes.len(), at) };
        if n < 0 {
            return Err(Error::io(path, io::Error::last_os_error()));
        }
        let n = usize::try_from(n).unwrap_or(0);
        if n == 0 {
            return Err(Error::io(
                path,
                io::Error::new(io::ErrorKind::WriteZero, "staged write made no progress"),
            ));
        }
        offset = offset.saturating_add(u64::try_from(n).unwrap_or(0));
        bytes = &bytes[n..];
    }
    Ok(())
}

fn truncate_to(fd: &OwnedFd, len: u64) -> io::Result<()> {
    let Ok(len) = libc::off_t::try_from(len) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "offset does not fit in off_t",
        ));
    };
    // SAFETY: `fd` is the staged temporary file this process owns.
    let rc = unsafe { libc::ftruncate(fd.as_raw_fd(), len) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

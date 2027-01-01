//! The very file that was looked at is what this process becomes. Between the
//! look and the end somebody may install another one, and that one may not run
//! here: then every program in the server would be gone.

use std::fs::{File, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::process::Command;

use crate::runtime::upgrade::{PinnedExecutable, have_same_bytes};

/// The installed program, held open since it was compared with the copy that
/// is tried.
pub(super) struct Checked {
    pinned: PinnedExecutable,
    /// Only Linux starts an open file.
    #[cfg(target_os = "linux")]
    file: File,
    was: Seen,
}

/// Which file, and as of when.
type Seen = (u64, u64, u64, i64, i64);

fn seen(file: &Metadata) -> Seen {
    let (at, nanos) = (file.mtime(), file.mtime_nsec());
    (file.dev(), file.ino(), file.size(), at, nanos)
}

impl Checked {
    /// It reads all of the program.
    pub(super) fn of(pinned: PinnedExecutable) -> io::Result<Self> {
        let file = File::open(&pinned.source_path)?;
        // First, so that what is written while it is read is noticed.
        let was = seen(&file.metadata()?);
        if !have_same_bytes(&file, &File::open(&pinned.path)?)? {
            return Err(changed());
        }
        Ok(Self {
            pinned,
            #[cfg(target_os = "linux")]
            file,
            was,
        })
    }

    /// Where it is installed.
    pub(super) fn installed(&self) -> &Path {
        &self.pinned.source_path
    }

    /// The copy that is tried.
    pub(super) fn tried(&self) -> &Path {
        &self.pinned.path
    }

    /// The directory of that copy.
    pub(super) fn copy(&self) -> &Path {
        self.pinned.dir.path()
    }

    /// A script is opened a second time, by what runs it. The open file is closed
    /// by then, and every program in the server would be gone.
    ///
    /// # Errors
    ///
    /// It is no program itself.
    #[cfg(target_os = "linux")]
    pub(super) fn starts_by_itself(&self) -> io::Result<()> {
        use std::os::unix::fs::FileExt as _;
        let mut begins = [0; 4];
        if self.file.read_at(&mut begins, 0)? == begins.len() && begins == *b"\x7fELF" {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "{} is not a program itself but a script or the like, and a server can't go on as one. Put the program `phux` there, then upgrade again; this server goes on, and nothing was lost",
            self.installed().display()
        )))
    }

    /// What starts it, to be used at once.
    ///
    /// # Errors
    ///
    /// It is no longer the one that was looked at.
    pub(super) fn command(&self) -> io::Result<Command> {
        // The open file stays this one, also when another takes its name. It
        // can still be written into.
        #[cfg(target_os = "linux")]
        let (now, program) = {
            use std::os::fd::AsRawFd as _;
            let open = format!("/proc/self/fd/{}", self.file.as_raw_fd());
            (self.file.metadata()?, open)
        };
        // Nothing here starts an open file, so the name is looked at last.
        #[cfg(not(target_os = "linux"))]
        let (now, program) = (std::fs::metadata(self.installed())?, self.installed());
        if seen(&now) != self.was {
            return Err(changed());
        }
        let mut command = Command::new(program);
        std::os::unix::process::CommandExt::arg0(&mut command, self.installed());
        Ok(command)
    }
}

/// Be called what the program is called. Linux names a process after the file
/// it was started from, which was a number.
pub(super) fn take_name(installed: Option<&Path>) {
    let name = installed.and_then(Path::file_name);
    if let Some(name) = name.filter(|_| cfg!(target_os = "linux")) {
        use std::os::unix::ffi::OsStrExt as _;
        drop(std::fs::write("/proc/self/comm", name.as_bytes()));
    }
}

fn changed() -> io::Error {
    io::Error::other("another program was installed meanwhile; this server goes on")
}

#[cfg(test)]
mod tests {
    use super::*;

    type Tested = Result<(), Box<dyn std::error::Error>>;

    /// A shell that is installed in `home` and was tried.
    fn installed(home: &Path) -> io::Result<Checked> {
        let source_path = home.join("phux");
        std::fs::copy("/bin/sh", &source_path)?;
        let dir = tempfile::tempdir_in(home)?;
        let path = dir.path().join("phux");
        std::fs::copy("/bin/sh", &path)?;
        Checked::of(PinnedExecutable {
            path,
            source_path,
            dir,
        })
    }

    #[test]
    fn what_was_checked_runs_or_nothing_does() -> Tested {
        let home = tempfile::tempdir()?;
        let checked = installed(home.path())?;
        let other = home.path().join("other");
        std::fs::write(&other, "not a program")?;
        std::fs::rename(&other, checked.installed())?;
        let command = checked.command();
        if cfg!(target_os = "linux") {
            let said = command?.args(["-c", "echo it runs"]).output()?;
            assert_eq!(said.stdout, b"it runs\n");
        } else {
            assert!(command.is_err());
        }
        Ok(())
    }

    #[test]
    fn one_that_is_written_into_does_not_run() -> Tested {
        let home = tempfile::tempdir()?;
        let checked = installed(home.path())?;
        checked.command()?;
        std::fs::write(checked.installed(), "not a program")?;
        assert!(checked.command().is_err());
        Ok(())
    }
}

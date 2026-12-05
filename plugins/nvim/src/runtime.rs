//! Short, owned, mode-0700 transient state. Never a PID-derived public socket.
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub struct Runtime {
    dir: PathBuf,
    cleanup: bool,
}

impl Runtime {
    pub fn create() -> io::Result<Self> {
        // /tmp is intentional: user runtime/cache paths can exceed sockaddr_un.
        let mut template = b"/tmp/phux-nvim.XXXXXX\0".to_vec();
        // SAFETY: mkdtemp receives a writable, NUL-terminated template and
        // creates a fresh 0700 directory atomically, replacing the six Xs.
        if unsafe { libc::mkdtemp(template.as_mut_ptr().cast()) }.is_null() {
            return Err(io::Error::last_os_error());
        }
        template.pop();
        let dir = PathBuf::from(String::from_utf8(template).expect("ASCII template"));
        Ok(Self { dir, cleanup: true })
    }

    /// The child adopts only our exact private layout, without following a
    /// directory symlink or deleting arbitrary files on behalf of a caller.
    pub fn adopt(socket: &Path) -> io::Result<Self> {
        let dir = socket
            .parent()
            .ok_or_else(|| io::Error::other("missing runtime directory"))?;
        if !is_runtime_layout(dir) {
            return Err(io::Error::other("unexpected runtime layout"));
        }
        let meta = std::fs::symlink_metadata(dir)?;
        // SAFETY: geteuid has no preconditions.
        let owned = meta.uid() == unsafe { libc::geteuid() };
        let private = meta.permissions().mode() & 0o777 == 0o700;
        if socket.file_name() != Some(std::ffi::OsStr::new("s"))
            || !meta.is_dir()
            || !owned
            || !private
        {
            return Err(io::Error::other(
                "runtime must be an owned private directory with socket s",
            ));
        }
        Ok(Self {
            dir: dir.to_owned(),
            cleanup: true,
        })
    }

    pub fn socket(&self) -> PathBuf {
        self.dir.join("s")
    }
    pub fn log(&self) -> PathBuf {
        self.dir.join("log")
    }

    /// Ownership passes to the detached daemon after successful spawn.
    pub fn release(mut self) {
        self.cleanup = false;
    }
}

fn is_runtime_layout(dir: &Path) -> bool {
    let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some(suffix) = name.strip_prefix("phux-nvim.") else {
        return false;
    };
    dir.parent() == Some(Path::new("/tmp"))
        && suffix.len() == 6
        && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if !self.cleanup {
            return;
        }
        for name in ["s", "log"] {
            let _ = std::fs::remove_file(self.dir.join(name));
        }
        // Never recursive: unknown files are not ours to remove.
        let _ = std::fs::remove_dir(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_bounded_and_adopted_cleanup() {
        let parent = Runtime::create().unwrap();
        let socket = parent.socket();
        assert!(socket.as_os_str().len() < 100);
        assert_eq!(
            std::fs::metadata(&parent.dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let child = Runtime::adopt(&socket).unwrap();
        parent.release();
        std::fs::write(child.log(), "test").unwrap();
        drop(child);
        assert!(!socket.parent().unwrap().exists());
    }
    #[test]
    fn public_directory_is_not_adopted() {
        assert!(Runtime::adopt(Path::new("/tmp/s")).is_err());
    }
}

//! The on-disk files one config load reads, plus the bytes of that read.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::ConfigError;

use super::resolve_user_stack;

/// One on-disk file a load reads. `text` is `None` only when the root is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedConfigSource {
    /// The layer path. The root is last.
    pub path: PathBuf,
    /// Bytes that load already read. `None` for a missing root.
    pub text: Option<String>,
}

/// Every on-disk file a load of `path` reads: each `extends` layer, then the
/// root. A missing root is just that path.
///
/// # Errors
///
/// The same layer errors as [`super::merged_with_budget`]: a bad `extends`
/// value, a cycle, or a layer that cannot be read.
pub fn loaded_config_files(path: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    Ok(loaded_config_sources(path, None)?
        .into_iter()
        .map(|source| source.path)
        .collect())
}

/// [`loaded_config_files`] plus the bytes each file contributed.
///
/// `max_file_bytes` fails closed. The file is opened once, `fstat`ed on that
/// descriptor, and read through `take(cap + 1)`. A FIFO, a device, or a
/// longer read is [`ConfigError::Io`] (the root) or [`ConfigError::LayerRead`]
/// (an `extends` layer). `None` keeps the unbounded read.
///
/// # Errors
///
/// The same layer errors as [`loaded_config_files`], plus the cap above.
pub fn loaded_config_sources(
    path: &Path,
    max_file_bytes: Option<u64>,
) -> Result<Vec<LoadedConfigSource>, ConfigError> {
    let Some(user_input) = read_root_text(path, max_file_bytes)? else {
        return Ok(vec![LoadedConfigSource {
            path: path.to_path_buf(),
            text: None,
        }]);
    };
    Ok(
        resolve_user_stack(&user_input, path, None, max_file_bytes, true)?
            .texts
            .into_iter()
            .map(|(path, text)| LoadedConfigSource {
                path,
                text: Some(text),
            })
            .collect(),
    )
}

/// `None` when `path` does not exist. A stamp cap reads the opened descriptor
/// and refuses a non-regular file or more than `max_file_bytes` bytes.
pub(super) fn read_root_text(
    path: &Path,
    max_file_bytes: Option<u64>,
) -> Result<Option<String>, ConfigError> {
    match read_text(path, max_file_bytes) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(ConfigError::Io(err)),
    }
}

/// Read `path`.
///
/// With a cap, open one descriptor, require it to be a regular file, and
/// stop after `cap + 1` bytes.
pub(super) fn read_text(path: &Path, max_file_bytes: Option<u64>) -> std::io::Result<String> {
    let Some(max_file_bytes) = max_file_bytes else {
        return std::fs::read_to_string(path);
    };
    let file = open_shared(path)?;
    let meta = file.metadata()?;
    ensure_regular(&meta)?;
    // `meta.len()` can be 0 for a file that then yields more than the cap.
    read_capped(meta.len(), &file, max_file_bytes)
}

/// Open `path` for a capped read.
///
/// Unix uses `O_NONBLOCK` so a FIFO swapped in under the path cannot block
/// the open. The type check is `fstat` of this descriptor. A symlink to a
/// regular file is followed.
fn open_shared(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NONBLOCK)
            .open(path)
    }
    #[cfg(not(unix))]
    {
        std::fs::File::open(path)
    }
}

/// `fstat` said this descriptor is not a regular file.
pub(super) fn ensure_regular(meta: &std::fs::Metadata) -> std::io::Result<()> {
    if meta.is_file() {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "configuration file is not a regular file",
        ))
    }
}

/// Count the bytes `reader` yields.
///
/// `_claimed_len` is the metadata size and is not the bound. The read stops
/// after `max_file_bytes + 1` bytes.
pub(super) fn read_capped(
    _claimed_len: u64,
    reader: impl Read,
    max_file_bytes: u64,
) -> std::io::Result<String> {
    let mut buf = Vec::new();
    reader
        .take(max_file_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if u64::try_from(buf.len()).unwrap_or(u64::MAX) > max_file_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::FileTooLarge,
            "configuration file exceeds the share stamp cap",
        ));
    }
    String::from_utf8(buf).map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{read_capped, read_text};

    /// Yields `left` bytes and records how many were pulled. Metadata length
    /// is not part of this reader: the caller passes `0`.
    struct Yield {
        left: usize,
        pulled: Arc<AtomicUsize>,
    }

    impl Read for Yield {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.left == 0 {
                return Ok(0);
            }
            let n = buf.len().min(self.left);
            buf[..n].fill(b'x');
            self.left -= n;
            self.pulled.fetch_add(n, Ordering::Relaxed);
            Ok(n)
        }
    }

    #[test]
    fn a_zero_length_claim_still_stops_past_the_cap() {
        let cap = 8u64;
        let pulled = Arc::new(AtomicUsize::new(0));
        let reader = Yield {
            left: usize::try_from(cap).expect("cap") + 50,
            pulled: Arc::clone(&pulled),
        };
        let result = read_capped(0, reader, cap);
        assert!(
            result.is_err(),
            "a zero metadata length must not accept more than the cap, got {result:?}"
        );
        let n = pulled.load(Ordering::Relaxed);
        assert!(
            n <= usize::try_from(cap).expect("cap") + 1,
            "the read pulled {n} bytes, past the cap"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_nonblocking_fifo_fails_the_fd_type_check() {
        use std::os::unix::fs::FileTypeExt as _;

        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("config.toml");
        let status = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .expect("mkfifo");
        assert!(status.success(), "mkfifo");
        assert!(
            std::fs::metadata(&path)
                .expect("fifo metadata")
                .file_type()
                .is_fifo()
        );
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let failed = read_text(&path, Some(64)).is_err();
            let _ = tx.send(failed);
        });
        let failed = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap_or_else(|err| {
                panic!("a fifo fd must fail closed without blocking: {err}");
            });
        assert!(failed, "fstat of the opened fifo must fail closed");
    }
}

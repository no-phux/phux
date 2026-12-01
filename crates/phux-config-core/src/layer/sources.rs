//! The on-disk files one config load reads, plus the bytes of that read.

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
/// `max_file_bytes` fails closed before the read. A FIFO, a device, or a
/// larger file is [`ConfigError::Io`] (the root) or [`ConfigError::LayerRead`]
/// (an `extends` layer) and is not opened. `None` keeps the unbounded read.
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

/// `None` when `path` does not exist. A stamp cap refuses a non-regular or
/// oversized file before opening it.
pub(super) fn read_root_text(
    path: &Path,
    max_file_bytes: Option<u64>,
) -> Result<Option<String>, ConfigError> {
    if let Some(max_file_bytes) = max_file_bytes {
        match std::fs::metadata(path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(ConfigError::Io(err)),
            Ok(meta) => {
                if let Some(err) = reject_unreadable(&meta, max_file_bytes) {
                    return Err(ConfigError::Io(err));
                }
            }
        }
    }
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(ConfigError::Io(err)),
    }
}

/// A share-stamp read. `None` means the file may be opened.
///
/// A FIFO, a device, or a file over `max_file_bytes` is refused here, before
/// any read, so the caller fails closed instead of blocking.
pub(super) fn reject_unreadable(
    meta: &std::fs::Metadata,
    max_file_bytes: u64,
) -> Option<std::io::Error> {
    if !meta.is_file() {
        return Some(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "configuration file is not a regular file",
        ));
    }
    if meta.len() > max_file_bytes {
        return Some(std::io::Error::new(
            std::io::ErrorKind::FileTooLarge,
            "configuration file exceeds the share stamp cap",
        ));
    }
    None
}

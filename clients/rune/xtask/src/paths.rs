//! Where the checkout's pieces are. The xtask always runs from source, so
//! its own manifest directory anchors them, as the scripts' `__file__` did.

use std::path::{Path, PathBuf};

/// `clients/rune/xtask`.
pub(crate) fn xtask() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// `clients/rune`.
pub(crate) fn rune() -> PathBuf {
    xtask()
        .parent()
        .map_or_else(|| PathBuf::from(".."), Path::to_path_buf)
}

/// The repository root.
pub(crate) fn repo() -> PathBuf {
    rune()
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| rune().join("../.."))
}

/// `clients/rune/ios`.
pub(crate) fn ios() -> PathBuf {
    rune().join("ios")
}

/// Absolute `path`, against the current directory when relative, with `.`
/// and `..` folded and symlinks resolved where the path exists (Python's
/// `Path.resolve()`).
pub(crate) fn resolve(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    };
    if let Ok(real) = absolute.canonicalize() {
        return real;
    }
    // Resolve the longest existing ancestor; keep the rest as written.
    let mut existing = absolute;
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name().map(ToOwned::to_owned) else {
            break;
        };
        tail.push(name);
        if !existing.pop() {
            break;
        }
    }
    let mut out = existing.canonicalize().unwrap_or(existing);
    for name in tail.into_iter().rev() {
        if name == ".." {
            out.pop();
        } else if name != "." {
            out.push(name);
        }
    }
    out
}

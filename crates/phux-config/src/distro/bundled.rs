//! One atomic selector for immutable built-in snapshots. Legacy absolute layer
//! paths remain exact; bare names redirect only marked/missing managed entries.
use super::DistroError;
use std::path::{Component, Path, PathBuf};

/// Atomic selector published by the existing package manager under the data root.
pub const BUNDLED_POINTER: &str = ".phux-bundled-current";

/// Resolve the selected immutable bundle root; never follow an arbitrary path.
///
/// # Errors
/// Invalid/unreadable selectors or missing selected revisions are named errors,
/// not permission to silently fall back to older mutable code.
pub fn bundled_snapshot(root: &Path) -> Result<Option<PathBuf>, DistroError> {
    let pointer = root.join(BUNDLED_POINTER);
    let Some(text) = read_selector(&pointer).map_err(|source| DistroError::Unreadable {
        path: pointer.clone(),
        source,
    })?
    else {
        return Ok(None);
    };
    let relative = Path::new(text.trim());
    if !valid_address(relative) {
        return Err(DistroError::Unreadable {
            path: pointer,
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid immutable bundled address",
            ),
        });
    }
    let snapshot = root.join(relative);
    if !snapshot.join("distros").is_dir() {
        return Err(DistroError::Unreadable {
            path: snapshot,
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "selected immutable bundle is unavailable",
            ),
        });
    }
    Ok(Some(snapshot))
}

fn read_selector(path: &Path) -> std::io::Result<Option<String>> {
    use std::io::Read as _;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other(
            "bundled selector is not a regular file",
        ));
    }
    let mut text = String::new();
    file.take(4097).read_to_string(&mut text)?;
    if text.len() > 4096 {
        return Err(std::io::Error::other("bundled selector exceeds 4096 bytes"));
    }
    Ok(Some(text))
}

fn valid_address(path: &Path) -> bool {
    let components = path.components().collect::<Vec<_>>();
    if components.len() != 4
        || !components
            .iter()
            .all(|entry| matches!(entry, Component::Normal(_)))
    {
        return false;
    }
    let parts = components
        .iter()
        .map(|entry| entry.as_os_str().to_str().unwrap_or(""))
        .collect::<Vec<_>>();
    parts[0] == "plugins"
        && parts[1] == "revisions"
        && valid_identity(parts[2])
        && valid_digest(parts[3])
}
fn valid_identity(text: &str) -> bool {
    text.strip_prefix("id-").is_some_and(|hex| {
        !hex.is_empty()
            && hex.len().is_multiple_of(2)
            && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}
fn valid_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(super) fn redirected_directory(dir: &Path) -> Result<Option<PathBuf>, DistroError> {
    if dir.file_name().is_none_or(|name| name != "distros") {
        return Ok(None);
    }
    let Some(root) = dir.parent() else {
        return Ok(None);
    };
    Ok(bundled_snapshot(root)?.map(|snapshot| snapshot.join("distros")))
}

pub(super) fn candidate(dir: &Path, name: &str) -> Result<PathBuf, DistroError> {
    let original = dir.join(name).join(format!("{name}.toml"));
    // Unmarked user copies outrank stock code and are never rewritten.
    if original.exists() && !dir.join(name).join(".phux-bundled").is_file() {
        return Ok(original);
    }
    Ok(redirected_directory(dir)?.map_or(original, |current| {
        current.join(name).join(format!("{name}.toml"))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_or_missing_revision_never_falls_back() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(BUNDLED_POINTER), "../outside").unwrap();
        assert!(bundled_snapshot(tmp.path()).is_err());
        let address = format!("plugins/revisions/id-61/{}", "a".repeat(64));
        std::fs::write(tmp.path().join(BUNDLED_POINTER), address).unwrap();
        assert!(bundled_snapshot(tmp.path()).is_err());
    }
}

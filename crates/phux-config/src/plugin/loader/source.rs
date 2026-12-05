//! Bind manifest bytes to one canonical source before deriving its package root.
//! Linked developer contents remain mutable; this is not a filesystem sandbox.
use super::super::PluginManifestError;
use std::fs::{File, Metadata, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

const MANIFEST_MAX_BYTES: u64 = 1024 * 1024;

pub(super) struct ManifestSource {
    pub(super) display_path: PathBuf,
    pub(super) canonical_path: PathBuf,
    pub(super) input: String,
}

pub(super) fn load_manifest_source(path: &Path) -> Result<ManifestSource, PluginManifestError> {
    let (display_path, canonical_path) = resolve_source_paths(path)?;
    #[cfg(test)]
    run_hook(&BEFORE_OPEN);
    let (file, metadata) = open_manifest(&canonical_path, &display_path)?;
    #[cfg(test)]
    run_hook(&AFTER_METADATA);
    let input = read_manifest_string(&file)?;
    #[cfg(test)]
    run_hook(&AFTER_MANIFEST_READ);
    verify_source(&canonical_path, &metadata, &display_path)?;
    Ok(ManifestSource {
        display_path,
        canonical_path,
        input,
    })
}

fn resolve_source_paths(path: &Path) -> Result<(PathBuf, PathBuf), PluginManifestError> {
    // Freeze the supplied alias before even selecting its directory/file form.
    // Only these fixed canonical paths may be opened; display is diagnostics only.
    let resolved = path.canonicalize()?;
    if resolved.is_dir() {
        let canonical = resolved.join("phux-plugin.toml").canonicalize()?;
        return Ok((path.join("phux-plugin.toml"), canonical));
    }
    Ok((path.to_path_buf(), resolved))
}

fn open_manifest(path: &Path, display: &Path) -> Result<(File, Metadata), PluginManifestError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // The caller already resolved legitimate developer symlinks. A new
        // leaf symlink is a replacement; a raced-in FIFO must not block open.
        options.custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(PluginManifestError::Invalid(format!(
            "{} is not a regular file",
            display.display()
        )));
    }
    reject_oversized(metadata.len())?;
    Ok((file, metadata))
}

fn read_manifest_string(reader: impl Read) -> Result<String, PluginManifestError> {
    let mut reader = reader.take(MANIFEST_MAX_BYTES + 1);
    let mut input = String::new();
    reader.read_to_string(&mut input)?;
    let len = u64::try_from(input.len()).map_err(|_| oversized_error())?;
    reject_oversized(len)?;
    Ok(input)
}

fn verify_source(
    path: &Path,
    opened: &Metadata,
    display: &Path,
) -> Result<(), PluginManifestError> {
    let resolved = path.canonicalize().map_err(|_| source_changed(display))?;
    if resolved != path {
        return Err(source_changed(display));
    }
    let current = std::fs::symlink_metadata(path).map_err(|_| source_changed(display))?;
    if !current.is_file() || !same_identity(opened, &current) {
        return Err(source_changed(display));
    }
    Ok(())
}

#[cfg(unix)]
fn same_identity(opened: &Metadata, current: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    (opened.dev(), opened.ino()) == (current.dev(), current.ino())
}

#[cfg(not(unix))]
fn same_identity(opened: &Metadata, current: &Metadata) -> bool {
    // Best-effort replacement observation on platforms without std device/inode
    // metadata. Canonical path equality and opened-file type/size still apply.
    opened.len() == current.len() && opened.modified().ok() == current.modified().ok()
}

fn source_changed(display: &Path) -> PluginManifestError {
    PluginManifestError::Invalid(format!(
        "{} changed source while loading; retry",
        display.display()
    ))
}

fn reject_oversized(len: u64) -> Result<(), PluginManifestError> {
    if len > MANIFEST_MAX_BYTES {
        return Err(oversized_error());
    }
    Ok(())
}

fn oversized_error() -> PluginManifestError {
    PluginManifestError::Invalid(format!(
        "plugin manifest exceeds {MANIFEST_MAX_BYTES} byte limit"
    ))
}

#[cfg(test)]
type TestHook = std::cell::RefCell<Option<Box<dyn FnOnce()>>>;

#[cfg(test)]
thread_local! {
    // Deterministic scheduler boundaries, not an alternative loader.
    static BEFORE_OPEN: TestHook = const { std::cell::RefCell::new(None) };
    static AFTER_METADATA: TestHook = const { std::cell::RefCell::new(None) };
    static AFTER_MANIFEST_READ: TestHook = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn run_hook(slot: &'static std::thread::LocalKey<TestHook>) {
    let hook = slot.with(|slot| slot.borrow_mut().take());
    if let Some(hook) = hook {
        hook();
    }
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "source_bounds_tests.rs"]
mod bounds_tests;

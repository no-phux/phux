//! Reading and validating a machine policy source (TOML file or macOS plist).

use std::path::Path;

#[cfg(unix)]
use crate::plugin::version::parse_version;

#[cfg(unix)]
use super::PolicyFile;
use super::Store;

/// A policy file larger than this is refused rather than read.
#[cfg(unix)]
const MAX_BYTES: u64 = 64 * 1024;

#[cfg(unix)]
const fn untrusted(reason: String, fix: Option<String>) -> Store {
    Store::Untrusted { reason, fix }
}

/// The ownership and mode a policy file and its directory need: owned by
/// `owner`, writable by no one else.
#[cfg(unix)]
fn check_owner_and_mode(path: &Path, meta: &std::fs::Metadata, owner: u32) -> Option<Store> {
    use std::os::unix::fs::MetadataExt as _;
    let shown = path.display();
    if meta.uid() != owner {
        return Some(untrusted(
            format!(
                "{shown} is owned by uid {}, but must be owned by root",
                meta.uid()
            ),
            Some(format!("sudo chown root {shown}")),
        ));
    }
    let mode = meta.mode() & 0o7777;
    (mode & 0o022 != 0).then(|| {
        untrusted(
            format!("{shown} has mode {mode:04o}, which lets other users write it"),
            Some(format!("sudo chmod go-w {shown}")),
        )
    })
}

#[cfg(unix)]
pub(super) fn load(path: &Path, owner: u32, parse: fn(&Path, &[u8]) -> Store) -> Store {
    use std::io::{ErrorKind, Read as _};
    use std::os::unix::fs::OpenOptionsExt as _;

    let shown = path.display();
    if let Some(dir) = path.parent() {
        match std::fs::metadata(dir) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Store::Absent,
            Err(err) => return untrusted(format!("{} cannot be read: {err}", dir.display()), None),
            Ok(meta) => {
                if let Some(bad) = check_owner_and_mode(dir, &meta, owner) {
                    return bad;
                }
            }
        }
    }
    let mut options = std::fs::OpenOptions::new();
    // A link could hand the check a file root does not control; a FIFO must
    // not block the read.
    options
        .read(true)
        .custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Store::Absent,
        Err(err) if err.raw_os_error() == Some(nix::libc::ELOOP) => {
            return untrusted(
                format!("{shown} is a symbolic link"),
                Some(format!(
                    "copy the file into place at {shown} instead of linking it"
                )),
            );
        }
        Err(err) => return untrusted(format!("{shown} cannot be read: {err}"), None),
    };
    let meta = match file.metadata() {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return untrusted(format!("{shown} is not a regular file"), None),
        Err(err) => return untrusted(format!("{shown} cannot be read: {err}"), None),
    };
    if let Some(bad) = check_owner_and_mode(path, &meta, owner) {
        return bad;
    }
    let mut bytes = Vec::new();
    if let Err(err) = file.take(MAX_BYTES + 1).read_to_end(&mut bytes) {
        return untrusted(format!("{shown} cannot be read: {err}"), None);
    }
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_BYTES {
        return untrusted(format!("{shown} is larger than {MAX_BYTES} bytes"), None);
    }
    parse(path, &bytes)
}

/// No machine policy outside Unix: phux serves remotely only from Unix.
#[cfg(not(unix))]
pub(super) fn load(_path: &Path, _owner: u32, _parse: fn(&Path, &[u8]) -> Store) -> Store {
    Store::Absent
}

#[cfg(not(unix))]
pub(super) fn parse_toml(_path: &Path, _bytes: &[u8]) -> Store {
    Store::Absent
}

#[cfg(unix)]
pub(super) fn parse_toml(path: &Path, bytes: &[u8]) -> Store {
    let parsed = std::str::from_utf8(bytes)
        .map_err(|err| err.to_string())
        .and_then(|text| toml::from_str::<PolicyFile>(text).map_err(|err| err.to_string()));
    match parsed {
        Ok(file) => checked(path, file),
        Err(err) => untrusted(format!("{}: {}", path.display(), err.trim_end()), None),
    }
}

/// A profile's plist: the same keys as the TOML file, read through the same
/// TOML model (plist's deserializer can't fill the flattened unknown keys).
/// `Payload*` keys some MDM tools copy in from the profile are not policy
/// and are skipped.
#[cfg(target_os = "macos")]
pub(super) fn parse_plist(path: &Path, bytes: &[u8]) -> Store {
    let parsed = plist::from_bytes::<plist::Value>(bytes)
        .map_err(|err| err.to_string())
        .and_then(|mut value| {
            let dict = value
                .as_dictionary_mut()
                .ok_or_else(|| "the top level is not a dictionary".to_owned())?;
            dict.retain(|key, _| !key.starts_with("Payload"));
            let value = toml::Value::try_from(&value).map_err(|err| err.to_string())?;
            value
                .try_into::<PolicyFile>()
                .map_err(|err| err.to_string())
        });
    match parsed {
        Ok(file) => checked(path, file),
        Err(err) => untrusted(format!("{}: {}", path.display(), err.trim_end()), None),
    }
}

#[cfg(unix)]
fn checked(path: &Path, file: PolicyFile) -> Store {
    if let Err(reason) = file.validate_routes() {
        return untrusted(format!("{}: {reason}", path.display()), None);
    }
    if let Some(min) = &file.min_version
        && parse_version(min).is_none()
    {
        return untrusted(
            format!(
                "{}: min-version must be a version like 1.2.3, not {}",
                path.display(),
                phux_protocol::text::quoted(min)
            ),
            None,
        );
    }
    Store::Valid(file)
}

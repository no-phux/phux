//! The `/tmp/phux-<user>` fallback, checked before a client dials into it.
//!
//! Anyone may make a directory in `/tmp`. One made first under this user's
//! name would hand their terminals to whoever listens there.

use std::io;
use std::path::Path;

/// Refuse a socket in this user's `/tmp` directory when others control it.
///
/// That is when it is a symlink, belongs to someone else, or can be written
/// by others. The server refuses to bind in one like that. Any other path is
/// the caller's choice.
///
/// # Errors
///
/// `PermissionDenied`, saying what is wrong with the directory.
#[cfg(unix)]
pub fn refuse_shared_tmp(socket: &Path) -> io::Result<()> {
    let name = format!("phux-{}", crate::instance::user_segment());
    let uid = nix::unistd::geteuid().as_raw();
    match socket.parent() {
        Some(dir) if is_fallback(dir, &name) => check(dir, uid),
        _ => Ok(()),
    }
}

/// Without `/tmp` there is no shared directory.
///
/// # Errors
///
/// Never.
#[cfg(not(unix))]
pub const fn refuse_shared_tmp(_socket: &Path) -> io::Result<()> {
    Ok(())
}

/// `/tmp/<name>` or, with a profile, `/tmp/<name>-<profile>`.
#[cfg(unix)]
fn is_fallback(dir: &Path, name: &str) -> bool {
    let tmp = [Path::new("/tmp"), Path::new("/private/tmp")];
    let rest = dir
        .file_name()
        .and_then(|own| own.to_str())
        .and_then(|own| own.strip_prefix(name));
    dir.parent().is_some_and(|parent| tmp.contains(&parent))
        && rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

#[cfg(unix)]
fn check(dir: &Path, uid: u32) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        // No directory, no server: the dial says so.
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let wrong = if !meta.is_dir() {
        "is not a directory"
    } else if meta.uid() != uid {
        "belongs to another user"
    } else if meta.mode() & 0o022 != 0 {
        "can be written by other users"
    } else {
        return Ok(());
    };
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("refusing to use {}: it {wrong}", dir.display()),
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn only_the_users_own_directory_in_tmp_is_checked() {
        for (dir, ours) in [
            ("/tmp/phux-ann", true),
            ("/private/tmp/phux-ann-dev", true),
            ("/tmp/phux-anna", false),
            ("/tmp", false),
            ("/run/user/7/phux-ann", false),
        ] {
            assert_eq!(is_fallback(Path::new(dir), "phux-ann"), ours, "{dir}");
        }
    }

    #[test]
    fn the_directory_must_be_the_users_and_closed_to_others() {
        let root = tempfile::tempdir().expect("tempdir");
        let uid = nix::unistd::geteuid().as_raw();
        let dir = root.path().join("phux-ann");
        assert!(check(&dir, uid).is_ok(), "nothing there yet");
        std::fs::create_dir(&dir).expect("made");
        let mode = |mode| {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).expect("chmod");
        };
        mode(0o755);
        assert!(check(&dir, uid).is_ok());
        assert!(check(&dir, uid.wrapping_add(1)).is_err(), "another owner");
        mode(0o775);
        assert!(check(&dir, uid).is_err(), "the group may write");
        mode(0o700);
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&dir, &link).expect("symlink");
        assert!(check(&link, uid).is_err(), "a symlink");
    }
}

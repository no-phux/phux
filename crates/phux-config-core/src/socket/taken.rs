//! What is at a socket's path when it is no socket. It is somebody's, and
//! phux neither removes it nor binds there.

use std::io;
use std::path::Path;

/// What to do about [`not_a_socket`].
pub const ANOTHER_PATH: &str =
    "phux leaves it as it is: name another path with `--socket` or PHUX_SOCKET";

/// Says what is at `path` if that is neither a socket nor a link to one.
/// `None` also when nothing is there, or it can't be looked at.
///
/// A link that leads nowhere counts: what it is for can't be told.
#[must_use]
#[cfg(unix)]
pub fn not_a_socket(path: &Path) -> Option<String> {
    use std::os::unix::fs::FileTypeExt as _;

    let kind = std::fs::symlink_metadata(path).ok()?.file_type();
    let is = if kind.is_socket() {
        return None;
    } else if kind.is_symlink() {
        match std::fs::metadata(path) {
            Ok(target) if target.file_type().is_socket() => return None,
            Ok(_) => "a link to something else",
            Err(_) => "a link that leads nowhere",
        }
    } else if kind.is_dir() {
        "a folder"
    } else if kind.is_file() {
        "an ordinary file"
    } else if kind.is_fifo() {
        "a named pipe"
    } else {
        "a device"
    };
    Some(format!("{} is {is}, not a socket", path.display()))
}

/// Without Unix sockets nothing is removed for one either.
#[must_use]
#[cfg(not(unix))]
pub const fn not_a_socket(_path: &Path) -> Option<String> {
    None
}

/// Remove the socket at `path`, or the link to one, and say whether it was
/// there. Whoever makes room for a socket of its own does it with this, after
/// finding out that nobody listens there.
///
/// # Errors
///
/// `AlreadyExists` for what is [`not_a_socket`], which stays. Else why it
/// could not be removed.
pub fn unlink_socket(path: &Path) -> io::Result<bool> {
    if let Some(what) = not_a_socket(path) {
        let why = format!("{what}; phux leaves it as it is");
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, why));
    }
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;

    use super::super::reap_stale;
    use super::*;

    #[test]
    fn only_a_socket_or_a_link_to_one_is_removed() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let at = |name: &str| dir.path().join(name);
        std::fs::write(at("file"), "mine")?;
        std::fs::create_dir(at("folder"))?;
        let made = std::process::Command::new("mkfifo")
            .arg(at("pipe"))
            .status()?;
        assert!(made.success());
        symlink(at("file"), at("to-file"))?;
        symlink(at("nothing"), at("to-nothing"))?;
        for (name, is) in [
            ("file", "an ordinary file"),
            ("folder", "a folder"),
            ("pipe", "a named pipe"),
            ("to-file", "a link to something else"),
            ("to-nothing", "a link that leads nowhere"),
        ] {
            let why = unlink_socket(&at(name)).map_err(|why| why.to_string());
            assert!(
                why.as_ref().is_err_and(|why| why.contains(is)),
                "{name}: {why:?}"
            );
            // Linux refuses a connection to these as it does to a dead socket.
            let _ = reap_stale(&at(name));
            assert!(at(name).symlink_metadata().is_ok(), "{name} is gone");
        }
        assert_eq!(std::fs::read(at("file"))?, b"mine");
        assert_eq!(
            not_a_socket(Path::new("/dev/null")).as_deref(),
            Some("/dev/null is a device, not a socket")
        );

        drop(UnixListener::bind(at("dead"))?);
        symlink(at("dead"), at("to-dead"))?;
        assert!(unlink_socket(&at("to-dead"))?);
        assert!(at("dead").exists(), "what a link leads to stays");
        assert!(unlink_socket(&at("dead"))?);
        assert!(!unlink_socket(&at("dead"))?);
        Ok(())
    }
}

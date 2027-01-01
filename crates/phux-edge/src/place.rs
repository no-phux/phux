//! Where the server of a socket keeps what is its own.

use std::io;
use std::path::{Path, PathBuf};

use phux_config::instance;

/// The socket's name in the server's directory.
pub const SOCKET: &str = phux_config::socket::LINE_TWO_SOCKET;

/// The directory of the server that listens on `socket`. As in 1.x, each socket
/// has its own, and it is the same one however its path is written.
///
/// # Errors
///
/// The way to the socket can't be followed.
pub fn dir_of(socket: &Path) -> io::Result<PathBuf> {
    dir_in(&instance::state_dir(), socket)
}

fn dir_in(state: &Path, socket: &Path) -> io::Result<PathBuf> {
    let (socket, usual) = (one(socket)?, one(&instance::runtime_dir().join(SOCKET))?);
    // Not inside: a 2.0 store is never put where 1.x keeps its state.
    let mut name = state.file_name().unwrap_or_default().to_owned();
    name.push(".two");
    let two = state.with_file_name(name);
    if socket == usual {
        return Ok(two.join("main"));
    }
    Ok(two.join("sockets").join(escape_socket(&socket)))
}

/// The one way to write a socket's path. The socket itself may be a link: that
/// is another name in another place.
fn one(socket: &Path) -> io::Result<PathBuf> {
    let whole = std::path::absolute(socket)?;
    match (whole.parent(), whole.file_name()) {
        (Some(dir), Some(name)) => Ok(real(dir)?.join(name)),
        _ => Ok(whole),
    }
}

/// `dir` without links, as far as it is there.
pub fn real(dir: &Path) -> io::Result<PathBuf> {
    let whole = std::path::absolute(dir)?;
    let mut missing = Vec::new();
    let mut at = whole.as_path();
    loop {
        match at.canonicalize() {
            Ok(found) => {
                return Ok(missing
                    .iter()
                    .rev()
                    .fold(found, |path, part| path.join(part)));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else {
                    return Err(error);
                };
                missing.push(name);
                at = parent;
            }
            Err(error) => return Err(error),
        }
    }
}

/// A socket path as one file name: ASCII letters, digits, `-`, and `_`
/// stand for themselves; every other byte is `%XX`, so distinct paths
/// never share a name.
#[must_use]
pub fn escape_socket(socket: &Path) -> String {
    use std::fmt::Write as _;
    use std::os::unix::ffi::OsStrExt as _;
    let mut name = String::new();
    for &byte in socket.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            name.push(char::from(byte));
        } else {
            let _ = write!(name, "%{byte:02X}");
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_socket_has_its_own() -> io::Result<()> {
        let state = Path::new("/home/me/.local/state/phux");
        let at = |socket: &Path| dir_in(state, socket);
        let own = at(&instance::runtime_dir().join(SOCKET))?;
        assert_eq!(own, Path::new("/home/me/.local/state/phux.two/main"));
        let (a, b) = (
            at("/tmp/a/phux2.sock".as_ref())?,
            at("/tmp/b/phux2.sock".as_ref())?,
        );
        assert_ne!(own, a);
        assert_ne!(a, b);
        Ok(())
    }

    #[test]
    fn a_socket_has_one_however_it_is_written() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let state = home.path().join("state");
        let (dir, link) = (home.path().join("dir"), home.path().join("link"));
        std::fs::create_dir(&dir)?;
        std::os::unix::fs::symlink(&dir, &link)?;
        let own = dir_in(&state, &dir.join(SOCKET))?;
        for way in [
            link.join(SOCKET),
            dir.join("./phux2.sock"),
            link.join("../dir/phux2.sock"),
        ] {
            assert_eq!(dir_in(&state, &way)?, own, "{}", way.display());
        }
        // From the folder that somebody is in.
        let here = std::env::current_dir()?;
        assert_eq!(
            dir_in(&state, SOCKET.as_ref())?,
            dir_in(&state, &here.join(SOCKET))?
        );
        Ok(())
    }
}

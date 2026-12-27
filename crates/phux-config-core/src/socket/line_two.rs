//! What the sockets of phux are called when nobody says.

use std::path::Path;

/// What the socket of a 2.0 server is called in its directory.
pub const LINE_TWO_SOCKET: &str = "phux2.sock";

/// What the socket of a 1.x server is called there. Both may run at once.
pub const LINE_ONE_SOCKET: &str = "phux.sock";

/// The socket of a person who names none, and so which server `phux` starts:
/// a 2.0 one.
pub const DEFAULT_SOCKET: &str = LINE_TWO_SOCKET;

/// Whether `socket` is called as those of a 2.0 server are, or leads to one that
/// is. No other kind listens there. A server has whatever name it is given, so
/// any other name but [`is_line_one`]'s says nothing.
#[must_use]
pub fn is_line_two(socket: &Path) -> bool {
    is_called(socket, LINE_TWO_SOCKET)
}

/// Whether `socket` is the place of a 1.x server, where none of 2.0 starts.
#[must_use]
pub fn is_line_one(socket: &Path) -> bool {
    is_called(socket, LINE_ONE_SOCKET)
}

fn is_called(socket: &Path, called: &str) -> bool {
    let real = socket.canonicalize();
    let path = real.as_deref().unwrap_or(socket);
    path.file_name().is_some_and(|name| name == called)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_socket_that_leads_to_a_2_0_one_is_one() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let at = |name: &str| dir.path().join(name);
        assert!(is_line_two(&at("phux2.sock")), "also while no server is up");
        std::fs::write(at("phux2.sock"), b"")?;
        std::os::unix::fs::symlink("phux2.sock", at("phux.sock"))?;
        assert!(is_line_two(&at("phux.sock")));
        assert!(!is_line_one(&at("phux.sock")));
        std::fs::remove_file(at("phux.sock"))?;
        std::fs::write(at("phux.sock"), b"")?;
        assert!(!is_line_two(&at("phux.sock")));
        assert!(is_line_one(&at("phux.sock")));
        assert!(!is_line_one(&at("s")) && !is_line_two(&at("s")));
        Ok(())
    }
}

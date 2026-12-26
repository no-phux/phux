//! How a 2.0 server's socket is told from any other.

use std::path::Path;

/// What the socket of a 2.0 server is called in its directory.
pub const LINE_TWO_SOCKET: &str = "phux2.sock";

/// What the socket of a 1.x server is called there. Both may run at once.
pub const LINE_ONE_SOCKET: &str = "phux.sock";

/// The socket of a person who names none, and so which server `phux` starts:
/// [`LINE_ONE_SOCKET`] is a 1.x one and [`LINE_TWO_SOCKET`] a 2.0 one. Nothing
/// else decides it.
pub const DEFAULT_SOCKET: &str = LINE_ONE_SOCKET;

/// Whether a 2.0 server listens on `socket`, or would: every one has a socket
/// of this name, and another path only leads to it. So nobody has to connect
/// to find out.
#[must_use]
pub fn is_line_two(socket: &Path) -> bool {
    let real = socket.canonicalize();
    let path = real.as_deref().unwrap_or(socket);
    path.file_name().is_some_and(|name| name == LINE_TWO_SOCKET)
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
        std::fs::remove_file(at("phux.sock"))?;
        std::fs::write(at("phux.sock"), b"")?;
        assert!(!is_line_two(&at("phux.sock")));
        Ok(())
    }
}

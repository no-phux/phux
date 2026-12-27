//! Where a server keeps what is to be there after it (ADR-0162).
//!
//! [`v2`] is that store. [`v1`] reads the records of phux 1.x, from which one is
//! made for whoever comes from there. Only a test writes them.

use std::path::{Path, PathBuf};

use phux_config::socket::LINE_ONE_SOCKET;

pub(crate) mod v1;
pub mod v2;
#[cfg(test)]
pub(crate) mod written;

/// Where in the state directory `state` a 1.x server on `socket` keeps its store.
pub(crate) fn store_in(state: &Path, socket: &Path) -> PathBuf {
    let org = state.join("org");
    if socket == phux_config::instance::runtime_dir().join(LINE_ONE_SOCKET) {
        return org.join("v1.sqlite3");
    }
    org.join("sockets")
        .join(format!("{}.v1.sqlite3", escape_socket(socket)))
}

/// A socket path as one file name: ASCII letters, digits, `-`, and `_`
/// stand for themselves; every other byte is `%XX`, so distinct paths
/// never share a name.
pub(crate) fn escape_socket(socket: &Path) -> String {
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
mod tests;

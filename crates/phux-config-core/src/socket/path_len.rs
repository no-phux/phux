//! The `sockaddr_un` path limit, checked alike by server bind and client
//! connect.

use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

/// Maximum byte length of a Unix-domain-socket path: `sun_path` (108 bytes on
/// Linux, 104 elsewhere) minus the trailing NUL.
pub const MAX_SOCKET_PATH_LEN: usize = if cfg!(target_os = "linux") { 107 } else { 103 };

/// Why `path` can never be bound or dialed, when it is too long for a
/// `sockaddr_un`. Server bind and client connect both say this, rather
/// than the kernel's opaque "path must be shorter than `SUN_LEN`".
#[must_use]
pub fn path_too_long(path: &Path) -> Option<String> {
    let len = path.as_os_str().len();
    (len > MAX_SOCKET_PATH_LEN).then(|| path_too_long_message(path, len))
}

/// The sentence for a socket path of `len` bytes over [`MAX_SOCKET_PATH_LEN`].
#[must_use]
pub fn path_too_long_message(path: &Path, len: usize) -> String {
    format!(
        "socket path {} is {len} bytes, but unix domain socket paths on this platform are \
         limited to {MAX_SOCKET_PATH_LEN} bytes; pick a shorter path (under /tmp, for \
         example) with PHUX_SOCKET or --socket",
        path.display()
    )
}

/// The temporary folder that has room for `socket`, a relative path.
///
/// It is the person's own, or `/tmp` when the path of a socket in that one is
/// too long. Others can write in `/tmp`, so the caller makes a private folder
/// there that did not exist before.
#[cfg(unix)]
#[must_use]
pub fn temp_dir_for_socket(socket: &Path) -> PathBuf {
    short_enough(std::env::temp_dir(), socket)
}

#[cfg(unix)]
fn short_enough(temp: PathBuf, socket: &Path) -> PathBuf {
    if path_too_long(&temp.join(socket)).is_some() {
        return PathBuf::from("/tmp");
    }
    temp
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_socket_leaves_a_temporary_folder_only_when_it_does_not_fit() {
        let socket = Path::new("phux-0/phux2.sock");
        let room = MAX_SOCKET_PATH_LEN - "/".len() - socket.as_os_str().len();
        let folder = |len: usize| PathBuf::from(format!("/{}", "a".repeat(len - 1)));
        assert_eq!(short_enough(folder(room), socket), folder(room));
        assert_eq!(short_enough(folder(room + 1), socket), Path::new("/tmp"));
    }
}

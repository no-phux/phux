//! The lock that serializes `phux project open` per server and session.

use std::path::Path;
use std::time::{Duration, Instant};

use super::trust;

/// Serialize opens by server socket and derived session name, including
/// empty-session shell seeding. The lock lives beside the socket, so even
/// clients with different config/state directories share it. Never unlink
/// the inode while another process may still hold it.
pub(super) fn open_lock(socket: &Path, session: &str) -> Result<std::fs::File, String> {
    let parent = socket
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    let dir = parent
        .canonicalize()
        .map_err(|err| format!("could not resolve {}: {err}", parent.display()))?;
    let socket_name = socket
        .file_name()
        .ok_or_else(|| format!("{} has no socket filename", socket.display()))?;
    let identity = format!("{}\0{session}", socket_name.to_string_lossy());
    let path = dir.join(format!(
        ".phux-project-open-{}.lock",
        trust::digest(identity.as_bytes())
    ));
    let file = rustix::fs::open(
        &path,
        rustix::fs::OFlags::CREATE
            | rustix::fs::OFlags::RDWR
            | rustix::fs::OFlags::CLOEXEC
            | rustix::fs::OFlags::NOFOLLOW,
        rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
    )
    .map(std::fs::File::from)
    .map_err(|err| format!("could not open {}: {err}", path.display()))?;
    if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(file),
            Err(rustix::io::Errno::WOULDBLOCK) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => return Err(format!("could not lock {}: {err}", path.display())),
        }
    }
}

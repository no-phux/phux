//! The server's own directory, and the socket in it.

use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use tokio::net::UnixListener;

use super::Error;
use crate::owner_dir;

const STORE: &str = "v2.sqlite3";

/// The socket's name in the server's directory.
pub const SOCKET: &str = phux_config::socket::LINE_TWO_SOCKET;

/// Make the directory ready and say where the store goes. Nothing is made
/// or changed where a 1.x phux keeps its state, or among anyone's other
/// files.
pub(super) fn prepare(dir: &Path) -> Result<PathBuf, Error> {
    let refuse = |why: String| Err(Error::Place(why));
    // Through every link, also when the last parts are yet to be made.
    let real = real(dir)?;
    for path in [dir, &real] {
        phux_config::production::refuse_line_two(path).map_err(Error::Place)?;
    }
    owner_dir::create(&real)?;
    let meta = std::fs::metadata(&real)?;
    if meta.uid() != nix::unistd::geteuid().as_raw() || meta.mode() & 0o022 != 0 {
        return refuse(format!("others can write in {}", real.display()));
    }
    let store = real.join(STORE);
    let is_ours = store.try_exists()?;
    if !is_ours && std::fs::read_dir(&real)?.next().is_some() {
        return refuse(format!(
            "{} holds other files; a 2.0 server needs a directory of its own",
            real.display()
        ));
    }
    Ok(store)
}

/// `dir` without links, as far as it is there.
fn real(dir: &Path) -> std::io::Result<PathBuf> {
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
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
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

/// Listen in the directory. The caller holds the store's lock.
pub(super) fn listen(dir: &Path) -> std::io::Result<UnixListener> {
    let path = dir.join(SOCKET);
    if let Ok(meta) = path.symlink_metadata()
        && meta.file_type().is_socket()
    {
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use super::{STORE, prepare};

    #[test]
    fn only_a_directory_of_its_own_will_do() -> Result<(), Box<dyn std::error::Error>> {
        let home = tempfile::tempdir()?;
        let new = home.path().join("two").join("deep");
        let store = prepare(&new)?;
        assert_eq!(store, new.canonicalize()?.join(STORE));
        assert!(!store.exists());
        // Its own store is no stranger's file.
        std::fs::write(&store, b"x")?;
        std::fs::write(new.join("phux2.sock"), b"x")?;
        prepare(&new)?;

        let used = home.path().join("used");
        std::fs::create_dir(&used)?;
        std::fs::write(used.join("notes"), b"x")?;
        prepare(&used).unwrap_err();
        assert_eq!(std::fs::read_dir(&used)?.count(), 1);
        Ok(())
    }
}

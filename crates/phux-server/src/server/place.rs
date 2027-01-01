//! The server's own directory, and the socket in it.

use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use phux_config::{instance, socket};
use tokio::net::UnixListener;

use super::{Error, came};
use crate::org_store::escape_socket;
use crate::org_store::v2::has_room;
use crate::owner_dir;
use crate::runtime::connections::socket::{
    SocketLock, handle_existing_socket, prepare_socket_dir, secure_socket_file,
};

/// The socket's name in the server's directory.
pub const SOCKET: &str = phux_config::socket::LINE_TWO_SOCKET;

/// The store's name there.
pub(super) const STORE: &str = "v2.sqlite3";

/// The directory of the server that listens on `socket`. As in 1.x, each socket
/// has its own, and it is the same one however its path is written.
///
/// # Errors
///
/// The way to the socket can't be followed.
pub fn dir_of(socket: &Path) -> io::Result<PathBuf> {
    dir_in(&instance::state_dir(), socket)
}

/// Whether a program that takes the place of the server on `socket` could open
/// its store. Where there is none to be seen, nothing is said against it.
///
/// # Errors
///
/// Why it could not, for a person.
pub fn store_has_room(socket: &Path) -> Result<(), String> {
    let store = dir_of(socket).map(|dir| dir.join(STORE));
    let there = store.ok().filter(|store| store.exists());
    there.map_or(Ok(()), |store| {
        has_room(&store).map_err(|why| why.to_string())
    })
}

/// Whether `dir` is that of the server on the usual socket.
pub(super) fn is_usual(dir: &Path) -> bool {
    dir_of(&instance::runtime_dir().join(SOCKET)).is_ok_and(|usual| usual == dir)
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
    if !is_ours && has_others(&real)? {
        return refuse(format!(
            "{} holds other files; the server needs a directory of its own",
            real.display()
        ));
    }
    Ok(store)
}

/// Whether there is more in `dir` than what a first start that was cut short
/// leaves.
fn has_others(dir: &Path) -> io::Result<bool> {
    for entry in std::fs::read_dir(dir)? {
        if entry?.file_name() != came::FILE {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `dir` without links, as far as it is there.
fn real(dir: &Path) -> io::Result<PathBuf> {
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

/// The server's socket. It is this server's own until this is dropped.
#[derive(Debug)]
pub(super) struct Address {
    path: PathBuf,
    /// `None` when it could not be had after an upgrade.
    _lock: Option<SocketLock>,
}

impl Address {
    /// Take it, unless another server has it.
    pub(super) fn claim(path: &Path) -> Result<Self, Error> {
        let refuse = |why: crate::ServerError| Error::Place(why.to_string());
        let path = std::path::absolute(path)?;
        socket::refuse_dev_on_production(&path).map_err(Error::Place)?;
        // Before a lock file is made beside it.
        if let Some(what) = socket::not_a_socket(&path) {
            return Err(Error::Place(format!("{what}; {}", socket::ANOTHER_PATH)));
        }
        prepare_socket_dir(&path).map_err(refuse)?;
        let lock = SocketLock::acquire(&path).map_err(|why| Error::Place(why.to_string()))?;
        Ok(Self {
            path,
            _lock: Some(lock),
        })
    }

    /// Have it again after an upgrade, which goes on also without the lock:
    /// whoever wants to start here finds the socket answering.
    pub(super) fn keep(path: &Path) -> Result<Self, Error> {
        let path = std::path::absolute(path)?;
        let lock = SocketLock::acquire(&path)
            .inspect_err(|why| tracing::warn!(%why, "the socket's lock was not had again"));
        Ok(Self {
            path,
            _lock: lock.ok(),
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Listen there. What a server left that is gone is taken away; one that
    /// answers is not.
    pub(super) async fn listen(&self) -> Result<UnixListener, Error> {
        let refuse = |why: crate::ServerError| Error::Place(why.to_string());
        handle_existing_socket(&self.path).await.map_err(refuse)?;
        let listener = UnixListener::bind(&self.path)?;
        secure_socket_file(&self.path).map_err(refuse)?;
        Ok(listener)
    }

    /// Nobody is to find the server any more.
    pub(super) fn leave(&self) {
        drop(socket::unlink_socket(&self.path));
    }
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

    #[test]
    fn only_a_directory_of_its_own_will_do() -> Result<(), Box<dyn std::error::Error>> {
        let home = tempfile::tempdir()?;
        let new = home.path().join("two").join("deep");
        let store = prepare(&new)?;
        assert_eq!(store, new.canonicalize()?.join(STORE));
        assert!(!store.exists());
        // One that was killed in its first moment left this.
        std::fs::write(new.join(came::FILE), b"x")?;
        prepare(&new)?;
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

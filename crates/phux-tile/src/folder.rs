//! What a program keeps on disk, beside the socket of its server and named after
//! that: the proof, and a folder for each tile while that is open.

use std::ffi::OsStr;
use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io::{Error, Result, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use phux_core::block::BlockKey;
use phux_resource::creator::Secret;

use crate::tile::Key;

/// How long a program that is just ending may still have a file.
const LEAVES_WITHIN: Duration = Duration::from_secs(5);
const LOOKS_EVERY: Duration = Duration::from_millis(50);
/// The file in the folder of a tile that has what its programs complain of.
const LOG: &str = "log";
/// More than this is not kept of it. The folder is in memory on Linux, and the
/// server needs room there too.
const MOST: u64 = 1024 * 1024;
const TRIMS_EVERY: Duration = Duration::from_secs(1);

/// The file for what the programs of a tile complain of. It is locked for as long
/// as anything runs that has it as its output, so what is left is seen.
///
/// # Errors
///
/// It cannot be made.
pub fn log(home: &Path) -> Result<File> {
    // Who writes goes on at its end, also after it was trimmed.
    let log = OpenOptions::new()
        .append(true)
        .create(true)
        .open(home.join(LOG))?;
    log.lock()?;
    Ok(log)
}

/// What they complained of.
#[must_use]
pub fn complaints(home: &Path) -> String {
    let said = std::fs::read(home.join(LOG)).unwrap_or_default();
    String::from_utf8_lossy(&said).into_owned()
}

/// Held by one program at a time: a second would take the first one's place at
/// the server, and that ends its tiles then.
#[derive(Debug)]
pub(crate) struct Folder {
    at: PathBuf,
    _lock: File,
}

impl Folder {
    /// Take the folder beside `socket`, named `name`, without what one
    /// that was killed left of its tiles there. `None` when another program has
    /// it.
    pub(crate) async fn take(socket: &Path, name: &str) -> Result<Option<Self>> {
        let at = beside(socket, name);
        let mut folder = DirBuilder::new();
        folder.recursive(true).mode(0o700).create(&at)?;
        is_ours(&at)?;
        let Some(lock) = hold(&at.join("lock")).await? else {
            return Ok(None);
        };
        for left in std::fs::read_dir(&at)? {
            let left = left?;
            if left.file_type()?.is_dir() && is_of_a_tile(&left.file_name()) {
                remove(&left.path()).await?;
            }
        }
        Ok(Some(Self { at, _lock: lock }))
    }

    /// Keep what the programs of all tiles complain of small, for as long as this
    /// is waited for.
    pub(crate) fn trims(&self) -> impl Future<Output = ()> + use<> {
        let at = self.at.clone();
        async move {
            loop {
                if let Err(why) = trim(&at) {
                    tracing::warn!(%why, "what programs complain of is not trimmed");
                }
                tokio::time::sleep(TRIMS_EVERY).await;
            }
        }
    }

    /// Whether there is still a place for a server.
    pub(crate) fn is_there(&self) -> bool {
        self.at.exists()
    }

    pub(crate) fn home(&self, (block, run): Key) -> PathBuf {
        self.at.join(format!("{block}-{}", run.0))
    }

    pub(crate) fn proof(&self) -> Option<Secret> {
        serde_json::from_slice(&std::fs::read(self.at.join("proof")).ok()?).ok()
    }

    /// Whoever has it has every tile. A half-written one must never be read.
    pub(crate) fn keep(&self, proof: &Secret) -> std::result::Result<(), String> {
        let new = self.at.join("proof.new");
        let kept = || {
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true).mode(0o600);
            let mut file = options.open(&new)?;
            file.write_all(&serde_json::to_vec(proof)?)?;
            file.sync_all()?;
            std::fs::rename(&new, self.at.join("proof"))
        };
        kept().map_err(|why| format!("the proof cannot be kept: {why}"))
    }
}

fn trim(folder: &Path) -> Result<()> {
    for tile in std::fs::read_dir(folder)? {
        let log = tile?.path().join(LOG);
        // A tile that has none, or ends just now, has nothing to trim.
        if std::fs::metadata(&log).is_ok_and(|log| log.len() > MOST) {
            OpenOptions::new().write(true).open(&log)?.set_len(0)?;
        }
    }
    Ok(())
}

/// `phux.windows` for `phux.sock`. It is short, as there are sockets in it, and
/// the way to one may have about a hundred characters.
fn beside(socket: &Path, name: &str) -> PathBuf {
    let of = socket.file_name().unwrap_or_default().to_string_lossy();
    let of = of.strip_suffix(".sock").unwrap_or(&of);
    socket.with_file_name(format!("{of}.{name}"))
}

/// An error: somebody else could have put something into this folder.
fn is_ours(at: &Path) -> Result<()> {
    let is = std::fs::symlink_metadata(at)?;
    let own = rustix::process::geteuid().as_raw();
    if is.is_dir() && is.uid() == own && is.mode().trailing_zeros() >= 6 {
        return Ok(());
    }
    let why = format!("{} has to be a folder that only you can open", at.display());
    Err(Error::other(why))
}

/// Whether [`Folder::home`] gives that name.
fn is_of_a_tile(name: &OsStr) -> bool {
    let parts = name.to_str().and_then(|name| name.rsplit_once('-'));
    parts
        .is_some_and(|(block, run)| block.parse::<BlockKey>().is_ok() && run.parse::<u64>().is_ok())
}

/// Remove the folder of a tile that ended. It says that it is over after this: who
/// waits for that may end this program then.
pub async fn tidy(home: &Path) {
    if let Err(why) = remove(home).await {
        tracing::warn!(%why, "the folder of a tile is left");
    }
}

/// Remove the folder of a tile, once nothing writes there any more.
async fn remove(home: &Path) -> Result<()> {
    if !home.exists() {
        // Not every tile keeps something.
        return Ok(());
    }
    drop(hold(&home.join(LOG)).await?);
    std::fs::remove_dir_all(home)
}

async fn hold(at: &Path) -> Result<Option<File>> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false).mode(0o600);
    let file = options.open(at)?;
    let until = Instant::now() + LEAVES_WITHIN;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::Error(why)) => return Err(why),
            Err(TryLockError::WouldBlock) if Instant::now() >= until => return Ok(None),
            Err(TryLockError::WouldBlock) => tokio::time::sleep(LOOKS_EVERY).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn runs<T>(of: impl Future<Output = T>) -> Result<T> {
        let runtime = tokio::runtime::Builder::new_current_thread();
        Ok({ runtime }.enable_time().build()?.block_on(of))
    }

    #[test]
    fn only_what_a_tile_left_is_removed() -> Result<()> {
        let beside = tempfile::tempdir()?;
        let socket = beside.path().join("a.sock");
        let of = beside.path().join("a.pages");
        let left = of.join(format!("{}-1", BlockKey::from_bytes([7; 16])));
        let others = [
            of.join("mine"),
            of.join("mine-1"),
            beside.path().join("pages/x"),
        ];
        DirBuilder::new().mode(0o700).create(&of)?;
        for folder in others.iter().chain([&left]) {
            std::fs::create_dir_all(folder)?;
        }
        let first = runs(Folder::take(&socket, "pages"))??;
        assert!(first.is_some());
        assert!(!left.exists());
        assert!(others.iter().all(|other| other.exists()));
        // Another server in that folder has a place of its own.
        let second = runs(Folder::take(&beside.path().join("b.sock"), "pages"))??;
        assert!(second.is_some());
        Ok(())
    }

    #[test]
    fn a_program_that_never_stops_complaining_fills_nothing() -> Result<()> {
        let beside = tempfile::tempdir()?;
        let home = beside.path().join("tile");
        std::fs::create_dir(&home)?;
        let mut says = log(&home)?;
        says.write_all(b"why")?;
        trim(beside.path())?;
        assert_eq!(complaints(&home), "why");
        says.write_all(&vec![b'x'; usize::try_from(MOST).unwrap_or(0)])?;
        trim(beside.path())?;
        says.write_all(b"the end")?;
        assert_eq!(complaints(&home), "the end");
        Ok(())
    }

    #[test]
    fn a_tile_that_kept_nothing_leaves_nothing() -> Result<()> {
        let beside = tempfile::tempdir()?;
        runs(remove(&beside.path().join("none")))?
    }

    #[test]
    fn a_folder_that_others_can_open_is_not_taken() -> Result<()> {
        let beside = tempfile::tempdir()?;
        let open = beside.path().join("a.pages");
        std::fs::create_dir(&open)?;
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755))?;
        let taken = runs(Folder::take(&beside.path().join("a.sock"), "pages"))?;
        assert!(taken.is_err());
        Ok(())
    }
}

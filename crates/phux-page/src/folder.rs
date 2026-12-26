//! What the program that has the pages keeps on disk, beside the socket of its
//! server: the proof, and a profile for each page while that is open.

use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io::{Result, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use phux_resource::creator::Secret;

use crate::browser::LOG;
use crate::page::Key;

/// How long a program that is just ending may still have a file.
const LEAVES_WITHIN: Duration = Duration::from_secs(5);
const LOOKS_EVERY: Duration = Duration::from_millis(50);

/// Held by one program at a time: a second would take the first one's place at
/// the server, and that ends its pages then.
#[derive(Debug)]
pub(crate) struct Folder {
    at: PathBuf,
    _lock: File,
}

impl Folder {
    /// Take the folder beside `socket`, without the profiles that one which
    /// was killed left there. They hold what people were signed in to. `None`
    /// when another program has it.
    pub(crate) async fn take(socket: &Path) -> Result<Option<Self>> {
        let at = socket.with_file_name("pages");
        let mut folder = DirBuilder::new();
        folder.recursive(true).mode(0o700).create(&at)?;
        let Some(lock) = hold(&at.join("lock")).await? else {
            return Ok(None);
        };
        for left in std::fs::read_dir(&at)? {
            let left = left?;
            if left.file_type()?.is_dir() {
                remove(&left.path()).await?;
            }
        }
        Ok(Some(Self { at, _lock: lock }))
    }

    /// Whether there is still a place for a server.
    pub(crate) fn is_there(&self) -> bool {
        self.at.exists()
    }

    pub(crate) fn profile(&self, (block, run): Key) -> PathBuf {
        self.at.join(format!("{block}-{}", run.0))
    }

    pub(crate) fn proof(&self) -> Option<Secret> {
        serde_json::from_slice(&std::fs::read(self.at.join("proof")).ok()?).ok()
    }

    /// Whoever has it has every page. A half-written one must never be read.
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

/// Remove what is left of a page. Its browser writes there until its end, which
/// is near.
pub(crate) async fn remove(home: &Path) -> Result<()> {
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

//! The last lines of each pane, in files that only the owner can read, so a
//! cold start can show them again (`docs/security.md`, "Kept scrollback").
//!
//! The engine hands over the primary screen's text; a thread writes it. Files
//! are named by the pane's key. Text is reduced to printable characters,
//! newlines and SGR ([`clean`]) on the way to disk and again on the way back,
//! because anything running as the user can edit it.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Display;
use std::hash::Hash;
use std::io::{self, Read as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use phux_terminal_api::KEPT_SCROLLBACK_MAX_BYTES;
use tokio::sync::oneshot;
use tracing::{error, warn};

mod text;
use text::{clean, compose, divider};

/// How soon the file of a removed or newly excluded pane is deleted.
pub(crate) const SWEEP: Duration = Duration::from_secs(1);
/// How long a stopping server waits for its last saves.
const FINISH: Duration = Duration::from_secs(5);

/// What names a pane's file.
pub(crate) trait Key: Copy + Ord + Hash + Display + FromStr + Send + 'static {}
impl<K: Copy + Ord + Hash + Display + FromStr + Send + 'static> Key for K {}

/// Where the kept lines are, and the writes its thread still owes.
#[derive(Debug)]
pub(crate) struct Files<K: Key> {
    dir: PathBuf,
    pub(crate) lines: u32,
    queue: Mutex<Queue<K>>,
    wake: Condvar,
    /// Its thread's end.
    done: Mutex<Option<oneshot::Receiver<()>>>,
}

#[derive(Debug)]
struct Queue<K> {
    /// The newest text per pane, or `None` to delete its file.
    pending: BTreeMap<K, Option<Vec<u8>>>,
    /// Panes that have a file, or are about to.
    known: HashSet<K>,
    stop: bool,
}

impl<K: Key> Files<K> {
    /// Keep that many lines of each pane in `dir`. With none, delete what an
    /// earlier run kept instead.
    pub(crate) fn open(dir: PathBuf, lines: u32) -> Option<Arc<Self>> {
        if lines == 0 && std::fs::symlink_metadata(&dir).is_err() {
            return None;
        }
        if let Err(refusal) = phux_config::production::refuse_dev_on_production_state(&dir) {
            error!("scrollback not kept: {refusal}");
            return None;
        }
        if lines == 0 {
            tokio::task::spawn_blocking(move || {
                if let Err(err) = std::fs::remove_dir_all(&dir) {
                    error!(dir = %dir.display(), error = %err, "kept scrollback not deleted");
                }
            });
            return None;
        }
        Self::start(dir, lines)
            .inspect_err(|err| error!(error = %err, "scrollback not kept"))
            .ok()
    }

    fn start(dir: PathBuf, lines: u32) -> io::Result<Arc<Self>> {
        open_dir(&dir)?;
        let known = known_files(&dir)?;
        let (over, done) = oneshot::channel();
        let files = Arc::new(Self {
            dir,
            lines,
            queue: Mutex::new(Queue {
                pending: BTreeMap::new(),
                known,
                stop: false,
            }),
            wake: Condvar::new(),
            done: Mutex::new(Some(done)),
        });
        let writer = Arc::clone(&files);
        std::thread::Builder::new()
            .name("phux-scrollback".to_owned())
            .spawn(move || {
                writer.run();
                let _ = over.send(());
            })?;
        Ok(files)
    }

    /// Write what is still owed, once every engine has stopped.
    pub(crate) async fn finish(&self) {
        self.queue().stop = true;
        self.wake.notify_one();
        let Some(ends) = self.ends() else { return };
        if tokio::time::timeout(FINISH, ends).await.is_err() {
            warn!("stopping before every pane's scrollback was saved");
        }
    }

    fn ends(&self) -> Option<oneshot::Receiver<()>> {
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        done.take()
    }

    /// What a new engine shows before its program's first output: the kept
    /// lines and a divider, all in history. The `rows`-tall screen starts
    /// blank, so nothing that reads the screen (agent rules, `phux wait`)
    /// takes old text for new.
    // ponytail: reads the file on the runtime thread, once per relaunch beside
    // a fork; move it to the writer's thread if restoring many panes stalls.
    pub(crate) fn seed(&self, key: K, rows: u16) -> Vec<u8> {
        if !self.queue().known.contains(&key) {
            return Vec::new();
        }
        match read(&self.path(key)) {
            Ok(text) => compose(&text, self.lines, rows, &divider()),
            Err(err) => {
                warn!(%key, error = %err, "kept scrollback not shown");
                Vec::new()
            }
        }
    }

    pub(crate) fn save(&self, key: K, text: Vec<u8>) {
        self.push(key, Some(text));
    }

    /// Delete the files of all but these.
    pub(crate) fn only(&self, keeps: impl Fn(K) -> bool) {
        let known: Vec<K> = self.queue().known.iter().copied().collect();
        for key in known.into_iter().filter(|key| !keeps(*key)) {
            self.push(key, None);
        }
    }

    fn push(&self, key: K, text: Option<Vec<u8>>) {
        let mut queue = self.queue();
        if text.is_some() {
            queue.known.insert(key);
        } else {
            queue.known.remove(&key);
        }
        queue.pending.insert(key, text);
        drop(queue);
        self.wake.notify_one();
    }

    fn queue(&self) -> MutexGuard<'_, Queue<K>> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn path(&self, key: K) -> PathBuf {
        self.dir.join(key.to_string())
    }

    /// The writer thread: every queued write, then the next, until stopped.
    fn run(&self) {
        loop {
            let mut queue = self.queue();
            let (key, text) = loop {
                if let Some(next) = queue.pending.pop_first() {
                    break next;
                }
                if queue.stop {
                    return;
                }
                queue = self
                    .wake
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            };
            drop(queue);
            if let Err(err) = self.write(key, text.as_deref()) {
                warn!(%key, error = %err, "scrollback file not updated");
            }
        }
    }

    fn write(&self, key: K, text: Option<&[u8]>) -> io::Result<()> {
        let path = self.path(key);
        let text = text
            .and_then(|text| std::str::from_utf8(text).ok())
            .map(|text| clean(text, self.lines))
            .filter(|text| !text.is_empty());
        let Some(text) = text else {
            return remove(&path);
        };
        open_dir(&self.dir)?;
        crate::autosave::write_atomic(&path, text.as_bytes())
    }
}

/// Make `dir` an owner-only directory of ours; refuse a link or a directory
/// another user owns.
fn open_dir(dir: &Path) -> io::Result<()> {
    crate::owner_dir::create(dir)?;
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.uid() != nix::unistd::geteuid().as_raw() {
        return Err(io::Error::other("not a directory this user owns"));
    }
    crate::owner_dir::tighten(dir)
}

/// The panes `dir` has files for. Anything else in it (an interrupted
/// write) is removed.
fn known_files<K: Key>(dir: &Path) -> io::Result<HashSet<K>> {
    let mut known = HashSet::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        match entry.file_name().to_str().map(str::parse) {
            Some(Ok(key)) => {
                known.insert(key);
            }
            _ => remove(&entry.path())?,
        }
    }
    Ok(known)
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// A kept file's text: a regular file of ours, bounded, UTF-8.
fn read(path: &Path) -> io::Result<String> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        // A pipe squatting on the name must not block the open.
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    let limit = KEPT_SCROLLBACK_MAX_BYTES as u64;
    if !meta.is_file() || meta.uid() != nix::unistd::geteuid().as_raw() || meta.len() > limit {
        return Err(io::Error::other("not a file phux wrote"));
    }
    let mut text = String::new();
    file.take(limit).read_to_string(&mut text)?;
    Ok(text)
}

//! The append side: one open log, its chain head, and its signing key.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use phux_config::AuditReads;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::fold::{ReadFolder, format_ts};
use super::{
    AuditActor, AuditRecord, GENESIS, KEEP_ROTATED, KEY_FILE, Kind, LOG_FILE, Outcome,
    PUBLIC_KEY_FILE, ROTATE_BYTES, RecordClass, SCHEMA_VERSION, record_class,
};

/// An open log: the live file, the chain head, and the signing key.
pub(crate) struct AuditLog {
    dir: PathBuf,
    /// The directory, exclusively `flock`ed: one writer per chain. Closing
    /// it (drop, or exec on upgrade) releases the lock.
    _lock: File,
    file: File,
    size: u64,
    next_seq: u64,
    prev: String,
    key: Ed25519KeyPair,
    host: String,
    reads: AuditReads,
    folder: ReadFolder,
    pub(super) rotate_at: u64,
}

impl std::fmt::Debug for AuditLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuditLog")
            .field("dir", &self.dir)
            .field("next_seq", &self.next_seq)
            .finish_non_exhaustive()
    }
}

impl AuditLog {
    /// Open (creating as needed) the log in `dir`, resuming its chain with the
    /// default [`AuditReads::Summary`] local-read folding mode.
    #[cfg(test)]
    pub(crate) fn open(dir: &Path) -> io::Result<Self> {
        Self::open_with_reads(dir, AuditReads::Summary)
    }

    /// Open (creating as needed) the log in `dir`, resuming its chain with
    /// `reads` controlling whether local owner reads fold into summaries.
    pub(crate) fn open_with_reads(dir: &Path, reads: AuditReads) -> io::Result<Self> {
        crate::owner_dir::create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        let lock = lock_dir(dir)?;
        let key = load_or_create_key(dir)?;
        let path = dir.join(LOG_FILE);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .mode(0o600)
            .open(&path)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        let (last, torn) = last_record(&mut file)?;
        // A crash mid-write leaves a torn line; end it so the next record
        // starts clean (verify reports the torn one).
        if torn {
            file.write_all(b"\n")?;
        }
        // Just rotated: the chain head is the last record of `.1`.
        let last = match (last, File::open(rotated(dir, 1))) {
            (Some(last), _) => Some(last),
            (None, Ok(mut previous)) => last_record(&mut previous)?.0,
            (None, Err(_)) => None,
        };
        let size = file.metadata()?.len();
        let host = nix::unistd::gethostname()
            .ok()
            .and_then(|host| host.into_string().ok())
            .unwrap_or_default();
        Ok(Self {
            dir: dir.to_owned(),
            _lock: lock,
            file,
            size,
            next_seq: last.as_ref().map_or(0, |last| last.seq.saturating_add(1)),
            prev: last.map_or_else(|| GENESIS.to_owned(), |last| last.hash),
            key,
            host,
            reads,
            folder: ReadFolder::default(),
            rotate_at: ROTATE_BYTES,
        })
    }

    /// Sign and append one record (or fold it when it is a local owner read
    /// under [`AuditReads::Summary`]).
    #[cfg(test)]
    pub(crate) fn append(&mut self, entry: Entry) -> io::Result<()> {
        self.append_with_client(entry, None, true)
    }

    /// Like [`Self::append`], tagging the local folding bucket with `client`
    /// and allowing callers to exempt mutating commands whose name starts with
    /// `GET_` (such as `GET_PERF { reset: true }`).
    pub(crate) fn append_with_client(
        &mut self,
        entry: Entry,
        client: Option<String>,
        foldable: bool,
    ) -> io::Result<()> {
        self.append_at(entry, client, foldable, jiff::Timestamp::now())
    }

    /// The same at a time that somebody else saw.
    pub(crate) fn append_at(
        &mut self,
        entry: Entry,
        client: Option<String>,
        foldable: bool,
        now: jiff::Timestamp,
    ) -> io::Result<()> {
        let due = self.folder.drain_if_due(now);
        self.write_entries(due, now)?;
        if foldable && ReadFolder::should_fold(self.reads, &entry) {
            let overflow = self.folder.record(&entry, client, now);
            return self.write_entries(overflow, now);
        }
        self.write_record(entry, now)
    }

    /// Keep the owner's reads like this from now on.
    pub(crate) const fn keeps_reads(&mut self, reads: AuditReads) {
        self.reads = reads;
    }

    /// Whether something is only counted, and not written yet.
    pub(crate) fn only_counts(&self) -> bool {
        !self.folder.is_drained().0
    }

    /// How often all that was counted has been written.
    pub(crate) fn times_settled(&self) -> u64 {
        self.folder.is_drained().1
    }

    /// Flush any folded summaries whose minute window has ended by `now`.
    pub(crate) fn flush_due_at(&mut self, now: jiff::Timestamp) -> io::Result<()> {
        let entries = self.folder.drain_if_due(now);
        self.write_entries(entries, now)
    }

    /// Flush all buffered folded summaries immediately (used on shutdown).
    pub(crate) fn flush_summaries(&mut self) -> io::Result<()> {
        self.flush_summaries_at(jiff::Timestamp::now())
    }

    pub(super) fn flush_summaries_at(&mut self, now: jiff::Timestamp) -> io::Result<()> {
        let entries = self.folder.drain_all();
        self.write_entries(entries, now)
    }

    fn write_entries(&mut self, entries: Vec<Entry>, now: jiff::Timestamp) -> io::Result<()> {
        for entry in entries {
            self.write_record(entry, now)?;
        }
        Ok(())
    }

    /// Sign and append one record; the chain advances only once it is written.
    fn write_record(&mut self, entry: Entry, now: jiff::Timestamp) -> io::Result<()> {
        let mut record = AuditRecord {
            v: SCHEMA_VERSION,
            seq: self.next_seq,
            ts: format_ts(now),
            host: self.host.clone(),
            kind: entry.kind,
            actor: entry.actor,
            action: entry.action,
            target: entry.target,
            outcome: entry.outcome,
            detail: entry.detail,
            prev: self.prev.clone(),
            hash: String::new(),
            sig: String::new(),
        };
        let digest = record.digest();
        record.hash = hex::encode(digest);
        record.sig =
            base64::engine::general_purpose::STANDARD.encode(self.key.sign(&digest).as_ref());
        let mut line = serde_json::to_vec(&record).map_err(io::Error::other)?;
        line.push(b'\n');
        let len = line.len() as u64;
        if self.size > 0 && self.size + len > self.rotate_at {
            self.rotate()?;
        }
        // One write per record, no fsync: the page cache survives a server
        // crash, and rotation and shutdown sync.
        if let Err(why) = self.file.write_all(&line) {
            // No part of it stays, or the next one would not stand alone.
            drop(self.file.set_len(self.size));
            return Err(why);
        }
        self.size += len;
        self.next_seq += 1;
        self.prev = record.hash;
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file.sync_all()?;
        for n in (1..KEEP_ROTATED).rev() {
            match std::fs::rename(rotated(&self.dir, n), rotated(&self.dir, n + 1)) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                _ => {}
            }
        }
        let path = self.dir.join(LOG_FILE);
        std::fs::rename(&path, rotated(&self.dir, 1))?;
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)?;
        self.size = 0;
        File::open(&self.dir)?.sync_all()
    }

    /// Flush the live file to stable storage.
    pub(crate) fn sync(&self) -> io::Result<()> {
        self.file.sync_all()
    }
}

impl Drop for AuditLog {
    fn drop(&mut self) {
        let _ = self.flush_summaries();
    }
}

/// One record's caller-supplied fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// What it is about.
    pub kind: Kind,
    /// Who acted.
    pub actor: AuditActor,
    /// The command or frame name, or the event.
    pub action: String,
    /// What it acted on.
    pub target: Option<String>,
    /// How it came out.
    pub outcome: Outcome,
    /// Kind-specific facts (an object).
    pub detail: Value,
}

impl Entry {
    /// This entry's record class (`security`, `change`, or `read`).
    #[must_use]
    pub fn class(&self) -> RecordClass {
        record_class(self.kind, &self.action, &self.actor)
    }
}

pub(super) fn rotated(dir: &Path, n: u32) -> PathBuf {
    dir.join(format!("{LOG_FILE}.{n}"))
}

fn load_or_create_key(dir: &Path) -> io::Result<Ed25519KeyPair> {
    let path = dir.join(KEY_FILE);
    let pkcs8 = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let generated = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
                .map_err(|_| io::Error::other("could not generate the audit key"))?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)?;
            file.write_all(generated.as_ref())?;
            file.sync_all()?;
            generated.as_ref().to_vec()
        }
        Err(err) => return Err(err),
    };
    let key = Ed25519KeyPair::from_pkcs8(&pkcs8)
        .map_err(|_| io::Error::other(format!("{} is not an ed25519 key", path.display())))?;
    let public = hex::encode(key.public_key().as_ref());
    let pub_path = dir.join(PUBLIC_KEY_FILE);
    if std::fs::read_to_string(&pub_path)
        .ok()
        .as_deref()
        .map(str::trim)
        != Some(public.as_str())
    {
        std::fs::write(&pub_path, format!("{public}\n"))?;
    }
    Ok(key)
}

/// How long [`lock_dir`] waits for another server to let go: long enough for
/// a restart's old image to finish exiting.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// Take the exclusive lock on `dir`. Two servers sharing a state directory
/// would otherwise both resume from the same head and fork the chain; the
/// second one runs without an audit log instead.
fn lock_dir(dir: &Path) -> io::Result<File> {
    use rustix::fs::{FlockOperation, flock};
    let handle = File::open(dir)?;
    let deadline = std::time::Instant::now() + LOCK_WAIT;
    loop {
        match flock(&handle, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(handle),
            Err(rustix::io::Errno::WOULDBLOCK) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(rustix::io::Errno::WOULDBLOCK) => {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    format!("{} is in use by another phux server", dir.display()),
                ));
            }
            Err(errno) => return Err(errno.into()),
        }
    }
}

/// The last complete record in `file`, and whether it ends in a torn line.
/// Reads only the tail: records are small.
fn last_record(file: &mut File) -> io::Result<(Option<AuditRecord>, bool)> {
    const TAIL: u64 = 256 * 1024;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    let torn = tail.last().is_some_and(|byte| *byte != b'\n');
    let last = tail
        .split(|byte| *byte == b'\n')
        .rev()
        .skip(usize::from(torn))
        .find(|line| !line.is_empty())
        .and_then(|line| serde_json::from_slice(line).ok());
    Ok((last, torn))
}

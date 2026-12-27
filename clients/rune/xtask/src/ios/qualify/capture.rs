//! Unvalidated, allowlisted forensic bytes of a failed run; never
//! qualification input.
//!
//! Every path component is opened with `O_NOFOLLOW` from `/`; a source must
//! be a regular, single-link file this user owns, at most 16 MiB and
//! unchanged while read; every copy is a new `0o600` file in a new `0o700`
//! directory.

use std::fs::File;
use std::io::{Read, Write as _};
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::path::{Component, Path};

use anyhow::{Context as _, Result, ensure};
use nix::errno::Errno;
use nix::fcntl::{OFlag, open, openat, renameat};
use nix::sys::stat::{FileStat, Mode, SFlag, fstat, mkdirat};
use nix::unistd::geteuid;
use serde_json::{Value, json};

use super::diagnostics::sha256;
use super::lane::Lane;

pub(crate) const DIRECTORY: &str = "UNVALIDATED-native-failure";
pub(crate) const STAGING_DIRECTORY: &str = "UNVALIDATED-before-seal";
/// Forensic retention only: never a native qualification/acceptance limit.
pub(crate) const MAX_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const SIZE_ERROR: &str = "forensic source exceeds 16 MiB limit";
const UNSAFE: &str = "unsafe source, changed bytes, or exclusive copy failed";
/// Only files the qualification probes write, never pairing or preferences.
#[rustfmt::skip]
const NATIVE_FILES: [&str; 13] = [
    "rune-qualification.json", "rune-tree.json", "rune-input-gate.json", "rune-glass.json",
    "rune-reader.json", "rune-background.json", "rune-foreground.json", "rune-lifecycle.json",
    "rune-probe-state.json", "rune-paste.json", "rune-hands.json", "rune-answer.json",
    "rune-hands-step.json",
];
const SEAL_FILES: [&str; 2] = ["status.json", "status.pending"];
const BACKGROUND: &str = "rune-background.json";

/// Why a source was not retained.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Missing,
    TooLarge,
    /// Not a safe regular file, changed while read, or the copy failed.
    Unsafe,
}

impl From<Errno> for Refusal {
    fn from(errno: Errno) -> Self {
        if errno == Errno::ENOENT {
            Self::Missing
        } else {
            Self::Unsafe
        }
    }
}

fn directory_flags() -> OFlag {
    OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC
}

/// Open `path`, anchoring every component, ancestors included, without
/// following a symlink.
pub(crate) fn directory(path: &Path) -> Result<OwnedFd> {
    let traverses = path.components().any(|c| c == Component::ParentDir);
    let absolute = path.is_absolute() && !traverses;
    ensure!(absolute, "forensic directory must be absolute");
    let mut descriptor = open("/", directory_flags(), Mode::empty())?;
    for component in path.components() {
        if let Component::Normal(part) = component {
            descriptor = openat(&descriptor, part, directory_flags(), Mode::empty())?;
        }
    }
    Ok(descriptor)
}

fn private_directory(parent: BorrowedFd<'_>, name: &str) -> Result<OwnedFd> {
    mkdirat(parent, name, Mode::from_bits_truncate(0o700))?;
    Ok(openat(parent, name, directory_flags(), Mode::empty())?)
}

/// The fields a capture must see unchanged across its read.
pub(crate) fn unchanged(before: &FileStat, after: &FileStat) -> bool {
    let times = |s: &FileStat| (s.st_mtime, s.st_mtime_nsec, s.st_ctime, s.st_ctime_nsec);
    let shape = |s: &FileStat| (s.st_size, s.st_nlink);
    times(before) == times(after) && shape(before) == shape(after)
}

/// At most [`MAX_BYTES`], reading one byte more to detect growth.
pub(crate) fn read_bounded(reader: impl Read) -> Result<Vec<u8>, Refusal> {
    let mut data = Vec::new();
    let read = reader.take(MAX_BYTES as u64 + 1).read_to_end(&mut data);
    read.map_err(|_| Refusal::Unsafe)?;
    if data.len() > MAX_BYTES {
        return Err(Refusal::TooLarge);
    }
    Ok(data)
}

/// `name` under `source`, refused unless safe; an oversized file is refused
/// by `fstat` before any read.
pub(crate) fn original_bytes(source: BorrowedFd<'_>, name: &str) -> Result<Vec<u8>, Refusal> {
    // NONBLOCK: an unsafe FIFO must not block before fstat can reject it.
    let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC;
    let file = File::from(openat(source, name, flags, Mode::empty())?);
    let before = fstat(&file)?;
    let kind = SFlag::from_bits_truncate(before.st_mode) & SFlag::S_IFMT;
    let owned = before.st_uid == geteuid().as_raw();
    if kind != SFlag::S_IFREG || before.st_nlink != 1 || !owned {
        return Err(Refusal::Unsafe);
    }
    if usize::try_from(before.st_size).map_or(true, |size| size > MAX_BYTES) {
        return Err(Refusal::TooLarge);
    }
    let data = read_bounded(&file)?;
    if !unchanged(&before, &fstat(&file)?) {
        return Err(Refusal::Unsafe);
    }
    Ok(data)
}

fn write_private(destination: BorrowedFd<'_>, name: &str, data: &[u8]) -> Result<()> {
    let flags = OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_NOFOLLOW;
    let file = openat(destination, name, flags, Mode::from_bits_truncate(0o600))?;
    Ok(File::from(file).write_all(data)?)
}

fn rejected(source: &str, file: &str) -> Value {
    json!({"source": source, "file": file, "status": "rejected"})
}

/// Copy `name` as `retained`, receipted with its size and hash, or why not.
fn capture_file(from: BorrowedFd<'_>, to: BorrowedFd<'_>, name: &str, kept: &str) -> Value {
    let mut row = rejected(name, kept);
    let copied = original_bytes(from, name).and_then(|data| {
        let written = write_private(to, kept, &data);
        let refused = |e: anyhow::Error| e.downcast::<Errno>().map_or(Refusal::Unsafe, Into::into);
        written.map(|()| data).map_err(refused)
    });
    match copied {
        Ok(data) => {
            row["status"] = "UNVALIDATED".into();
            row["bytes"] = data.len().into();
            row["sha256"] = sha256(&data).into();
        }
        Err(Refusal::Missing) => row["status"] = "missing".into(),
        Err(Refusal::TooLarge) => row["error"] = SIZE_ERROR.into(),
        Err(Refusal::Unsafe) => row["error"] = UNSAFE.into(),
    }
    row
}

impl Lane {
    /// Move the pre-seal background receipt's inode aside, unread, while its
    /// producer may still run.
    pub(crate) fn stage_failure_background(&mut self) -> Result<()> {
        let documents = self.documents.as_deref();
        let documents = documents.context("app data container unavailable")?;
        let source = directory(documents)?;
        let staged = private_directory(source.as_fd(), STAGING_DIRECTORY)?;
        match renameat(&source, BACKGROUND, &staged, BACKGROUND) {
            Ok(()) => self.failure_background_staged = true,
            // No earlier acknowledgement; the normal seal handshake still runs.
            Err(Errno::ENOENT) => {}
            Err(errno) => return Err(errno.into()),
        }
        Ok(())
    }

    fn capture_staged_background(&self, to: BorrowedFd<'_>, prefix: &str) -> Value {
        let source = format!("{STAGING_DIRECTORY}/{BACKGROUND}");
        let retained = format!("{prefix}rune-background.before-seal.json");
        let mut row = rejected(&source, &retained);
        let staged = self.failure_background_staged;
        let documents = self.documents.as_ref().filter(|_| staged);
        let staged = documents.map(|d| directory(&d.join(STAGING_DIRECTORY)));
        match staged {
            Some(Ok(staged)) => {
                row = capture_file(staged.as_fd(), to, BACKGROUND, &retained);
                row["source"] = source.into();
            }
            Some(Err(error)) if error.downcast_ref() != Some(&Errno::ENOENT) => {
                row["error"] = "staged background container unavailable or unsafe".into();
            }
            None | Some(Err(_)) => row["status"] = "missing".into(),
        }
        row
    }

    /// The receipt rows, and why nothing could be copied, if so.
    fn capture_sources(&self, to: BorrowedFd<'_>, prefix: &str, quiescent: bool) -> (Value, Value) {
        let native = |name: &&str| ((*name).to_owned(), prefix.to_owned() + name);
        let native = NATIVE_FILES.iter().map(native);
        let seal = |name| format!("{prefix}rune-connection-diagnostics.{name}");
        let seals = SEAL_FILES.iter().map(|name| (seal(name), seal(name)));
        let names: Vec<(String, String)> = native.chain(seals).collect();
        let refuse = |why: &str| {
            let mut rows: Vec<_> = names.iter().map(|(n, file)| rejected(n, file)).collect();
            let staged = format!("{STAGING_DIRECTORY}/{BACKGROUND}");
            let kept = format!("{prefix}rune-background.before-seal.json");
            rows.push(rejected(&staged, &kept));
            (rows.into(), why.into())
        };
        if !quiescent {
            return refuse(
                "owned simulator shutdown did not establish producer quiescence; \
                           no bytes copied",
            );
        }
        let Some(documents) = &self.documents else {
            return refuse("app data container unavailable; no bytes copied");
        };
        let Ok(source) = directory(documents) else {
            return refuse("app data container unavailable or unsafe; no bytes copied");
        };
        let copy = |(name, file): &(String, String)| capture_file(source.as_fd(), to, name, file);
        let mut rows: Vec<Value> = names.iter().map(copy).collect();
        rows.push(self.capture_staged_background(to, prefix));
        (rows.into(), Value::Null)
    }

    /// Capture once, after shutdown and before delete, into a new
    /// UNVALIDATED-native-failure; malformed bytes stay original.
    pub(crate) fn preserve_failure_evidence(&mut self, quiescent: bool) -> Result<Option<Value>> {
        if self.failure_evidence_receipt.is_some() {
            return Ok(self.failure_evidence_receipt.clone());
        }
        // No owned qualification producer was launched.
        let Some(&prefix) = self.diagnostic_prefixes.last() else {
            return Ok(None);
        };
        let output = directory(&self.out)?;
        // Never reuse or clobber an earlier capture.
        let destination = private_directory(output.as_fd(), DIRECTORY)?;
        let (files, limitation) = self.capture_sources(destination.as_fd(), prefix, quiescent);
        let phase = if prefix.is_empty() {
            "initial"
        } else {
            "resumed"
        };
        let receipt = json!({"schema": 1, "status": "UNVALIDATED", "quiescent": quiescent,
            "phase": phase, "limitation": limitation, "files": files});
        let written = serde_json::to_string_pretty(&receipt)? + "\n";
        write_private(destination.as_fd(), "receipt.json", written.as_bytes())?;
        self.failure_evidence_receipt = Some(receipt.clone());
        Ok(Some(receipt))
    }
}

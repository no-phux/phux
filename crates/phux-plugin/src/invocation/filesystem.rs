use super::{MAX_INVOCATION_RECEIPT_BYTES, Record, invalid};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Bounded wait for normal store transactions across concurrent sessions and
/// `fsync`-heavy `preserve`/`resolve` writes, while still failing closed if an
/// external owner wedges on the store lock.
const TRANSACTION_LOCK_WAIT: Duration = Duration::from_secs(5);
/// Short bound for `Owner::drop`: an unpreserved allocation already has a
/// durable initial receipt, so `Drop` must never block on a wedged owner.
const DROP_LOCK_WAIT: Duration = Duration::from_millis(500);
const MIN_LOCK_BACKOFF: Duration = Duration::from_millis(1);
const MAX_LOCK_BACKOFF: Duration = Duration::from_millis(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    device: u64,
    inode: u64,
}
impl Identity {
    pub(super) fn of(metadata: &Metadata) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            if !metadata.is_dir() && !metadata.is_file() {
                return Err(invalid("identity requires a directory or regular file"));
            }
            Ok(Self {
                device: metadata.dev(),
                inode: metadata.ino(),
            })
        }
        #[cfg(not(unix))]
        {
            let _ = metadata;
            Err(unsupported())
        }
    }
}

#[derive(Debug)]
pub(super) struct Root {
    pub(super) path: PathBuf,
    pub(super) identity: Identity,
    file: Mutex<File>,
}
impl Root {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let file = prepare_root(path)?;
        let identity = Identity::of(&file.metadata()?)?;
        let root = Self {
            path: path.canonicalize()?,
            identity,
            file: Mutex::new(file),
        };
        root.validate()?;
        Ok(root)
    }
    pub(super) fn validate(&self) -> io::Result<()> {
        if self.path.canonicalize()? != self.path
            || directory_identity(&self.path)? != self.identity
        {
            return Err(invalid("invocation store changed identity"));
        }
        Ok(())
    }
    pub(super) fn lock(&self) -> io::Result<Held<'_>> {
        self.lock_within(TRANSACTION_LOCK_WAIT)
    }
    pub(super) fn lock_for_drop(&self) -> io::Result<Held<'_>> {
        self.lock_within(DROP_LOCK_WAIT)
    }
    pub(super) fn lock_within(&self, wait: Duration) -> io::Result<Held<'_>> {
        let deadline = Instant::now() + wait;
        let mut backoff = MIN_LOCK_BACKOFF;
        loop {
            match self.try_hold() {
                Ok(held) => return Ok(held),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(error);
                    }
                    #[cfg(test)]
                    ON_ROOT_LOCK_BUSY.with(|hook| {
                        if let Some(hook) = hook.borrow_mut().take() {
                            hook();
                        }
                    });
                    std::thread::sleep(backoff.min(deadline.saturating_duration_since(now)));
                    backoff = (backoff * 2).min(MAX_LOCK_BACKOFF);
                }
                Err(error) => return Err(error),
            }
        }
    }
    fn try_hold(&self) -> io::Result<Held<'_>> {
        let file = self.file.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => store_busy(),
            std::sync::TryLockError::Poisoned(_) => {
                io::Error::other("invocation store lock poisoned")
            }
        })?;
        lock_root(&file)?;
        let held = Held(file);
        self.validate()?;
        Ok(held)
    }
}
pub(super) struct Held<'a>(MutexGuard<'a, File>);
impl Held<'_> {
    pub(super) fn sync(&self) -> io::Result<()> {
        self.0.sync_all()
    }
}
impl Drop for Held<'_> {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn store_busy() -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, "invocation store busy")
}
pub(super) fn lock_root(file: &File) -> io::Result<()> {
    file.try_lock().map_err(|error| match error {
        std::fs::TryLockError::WouldBlock => store_busy(),
        std::fs::TryLockError::Error(error) => error,
    })
}
pub(super) fn lock_pin(file: &File, exclusive: bool) -> io::Result<()> {
    let result = if exclusive {
        file.try_lock()
    } else {
        file.try_lock_shared()
    };
    result.map_err(|error| match error {
        std::fs::TryLockError::WouldBlock => io::Error::new(
            io::ErrorKind::WouldBlock,
            "invocation has live pins or a busy owner",
        ),
        std::fs::TryLockError::Error(error) => error,
    })
}
fn supported() -> io::Result<()> {
    if cfg!(unix) {
        Ok(())
    } else {
        Err(unsupported())
    }
}
fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "durable invocation leases require Unix filesystem ownership",
    )
}

fn options(directory: bool, create: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(!directory).create_new(create);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let flags = nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK;
        options.mode(0o600).custom_flags(if directory {
            flags | nix::libc::O_DIRECTORY
        } else {
            flags
        });
    }
    options
}
fn private(metadata: &Metadata, is_directory: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        // SAFETY: geteuid takes no pointers and only reads this process's UID.
        let uid = unsafe { nix::libc::geteuid() };
        let expected = if is_directory { 0o700 } else { 0o600 };
        if metadata.uid() != uid || metadata.mode() & 0o777 != expected {
            return Err(invalid(
                "invocation node is not private and owner-controlled",
            ));
        }
        if !is_directory && metadata.nlink() != 1 {
            return Err(invalid("invocation file has unexpected hard links"));
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (metadata, is_directory);
        Err(unsupported())
    }
}
pub(super) fn directory(path: &Path) -> io::Result<File> {
    supported()?;
    let file = options(true, false).open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_dir() {
        return Err(invalid("invocation node is not a directory"));
    }
    private(&metadata, true)?;
    Ok(file)
}
pub(super) fn directory_identity(path: &Path) -> io::Result<Identity> {
    Identity::of(&directory(path)?.metadata()?)
}
pub(super) fn file(path: &Path, create: bool) -> io::Result<File> {
    supported()?;
    let file = options(false, create).open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(invalid("invocation node is not a regular file"));
    }
    private(&metadata, false)?;
    Ok(file)
}
pub(super) fn make_directory(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(path)
}
pub(super) fn read(path: &Path) -> io::Result<Record> {
    let mut file = file(path, false)?;
    if file.metadata()?.len() > MAX_INVOCATION_RECEIPT_BYTES as u64 {
        return Err(invalid("invocation receipt exceeds byte limit"));
    }
    #[cfg(test)]
    AFTER_READ_METADATA.with(|hook| {
        if let Some(hook) = hook.borrow_mut().take() {
            hook();
        }
    });
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_INVOCATION_RECEIPT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    #[cfg(test)]
    READ_BYTES.with(|count| count.set(bytes.len()));
    if bytes.len() > MAX_INVOCATION_RECEIPT_BYTES {
        return Err(invalid("invocation receipt exceeds byte limit"));
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}
pub(super) fn preserved(container: &Path) -> io::Result<bool> {
    match file(&container.join("preserved"), false) {
        Ok(marker) => {
            if marker.metadata()?.len() != 0 {
                return Err(invalid("invocation preservation marker is corrupt"));
            }
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
pub(super) fn mark_preserved(container: &Path) -> io::Result<()> {
    if !preserved(container)? {
        let _marker = file(&container.join("preserved"), true)?;
    }
    file(&container.join("preserved"), false)?.sync_all()?;
    directory(container)?.sync_all()
}

pub(super) fn publish(directory: &Path, record: &Record) -> io::Result<()> {
    let bytes = serde_json::to_vec(record).map_err(io::Error::other)?;
    if bytes.len() > MAX_INVOCATION_RECEIPT_BYTES {
        return Err(invalid("encoded invocation receipt exceeds byte limit"));
    }
    let (stage, _file) = stage_receipt(directory, &bytes)?;
    std::fs::rename(stage, directory.join(super::RECORD))?;
    #[cfg(test)]
    fault(PublishStage::AfterRename)?;
    self::directory(directory)?.sync_all()
}

fn stage_receipt(directory: &Path, bytes: &[u8]) -> io::Result<(PathBuf, File)> {
    // One fixed slot bounds crash leftovers. Store locking serializes updates;
    // the unique initial allocator publishes before it admits a session.
    let stage = directory.join("receipt.next");
    discard_stage(&stage)?;
    let mut temporary = file(&stage, true)?;
    temporary.write_all(bytes)?;
    temporary.sync_all()?;
    #[cfg(test)]
    fault(PublishStage::BeforeRename)?;
    verify_stage(&temporary, &stage)?;
    Ok((stage, temporary))
}
fn verify_stage(temporary: &File, path: &Path) -> io::Result<()> {
    let opened = Identity::of(&temporary.metadata()?)?;
    let current = Identity::of(&file(path, false)?.metadata()?)?;
    if opened != current {
        return Err(invalid("invocation staging file changed identity"));
    }
    Ok(())
}

fn discard_stage(path: &Path) -> io::Result<()> {
    match file(path, false) {
        Ok(file) => {
            if file.metadata()?.len() > MAX_INVOCATION_RECEIPT_BYTES as u64 {
                return Err(invalid("invocation staging file exceeds byte limit"));
            }
            drop(file);
            std::fs::remove_file(path)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn prepare_root(path: &Path) -> io::Result<File> {
    supported()?;
    if !path.is_absolute() {
        return Err(invalid("invocation store requires an absolute path"));
    }
    let parents = creation_parents(path)?;
    crate::paths::create_state_dir(path)?;
    let file = directory(path)?;
    sync_creation(&file, parents)?;
    Ok(file)
}
fn sync_creation(file: &File, parents: Vec<PathBuf>) -> io::Result<()> {
    file.sync_all()?;
    for parent in parents {
        File::open(parent.canonicalize()?)?.sync_all()?;
    }
    Ok(())
}
fn creation_parents(path: &Path) -> io::Result<Vec<PathBuf>> {
    let mut parents = vec![
        path.parent()
            .ok_or_else(|| invalid("store has no parent"))?
            .to_owned(),
    ];
    let mut current = path;
    while !current.try_exists()? {
        let parent = current
            .parent()
            .ok_or_else(|| invalid("store has no existing ancestor"))?;
        parents.push(parent.to_owned());
        current = parent;
    }
    parents.dedup();
    Ok(parents)
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PublishStage {
    BeforeRename,
    AfterRename,
    Resolved,
}
#[cfg(test)]
thread_local! {
    pub(super) static FAULT: std::cell::Cell<Option<PublishStage>> = const { std::cell::Cell::new(None) };
    pub(super) static AFTER_READ_METADATA: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    pub(super) static ON_ROOT_LOCK_BUSY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    pub(super) static READ_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
#[cfg(test)]
pub(super) fn fault(stage: PublishStage) -> io::Result<()> {
    if FAULT.with(|fault| {
        if fault.get() == Some(stage) {
            fault.set(None);
            true
        } else {
            false
        }
    }) {
        return Err(io::Error::other(
            "injected invocation publication interruption",
        ));
    }
    Ok(())
}

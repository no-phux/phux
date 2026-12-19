//! Same-path courier pins and bounded, host-owned unresolved retirement receipts.
//! Receipts are evidence, never native RPC/termination authority.
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

mod filesystem;
mod store;
use filesystem::{Identity, Root};

/// Maximum active, unresolved and interrupted-cleanup containers per store.
pub const MAX_INVOCATIONS: usize = 128;
/// Maximum opaque host evidence UTF-8 bytes per receipt.
pub const MAX_INVOCATION_EVIDENCE_BYTES: usize = 8192;
/// Maximum encoded receipt bytes, including escaped evidence.
pub const MAX_INVOCATION_RECEIPT_BYTES: usize = 65536;
const FILES: &str = "files";
const PIN: &str = "pin";
const RECORD: &str = "receipt.json";
const RESOLVED: &str = "resolved-";

/// Cloneable pin of the exact directory supplied to this invocation's native readers.
#[derive(Clone, Debug)]
pub struct InvocationLease(Arc<Owner>);
impl InvocationLease {
    /// The same absolute courier path throughout this lease's lifetime.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0.path
    }
    /// Captured store, without guessing a profile or reopening configuration.
    #[must_use]
    pub fn store(&self) -> InvocationStore {
        self.0.store.clone()
    }

    pub(crate) fn create(package: &Path, state: &Path) -> io::Result<Self> {
        let store = InvocationStore::open(&InvocationStore::default_path())?;
        let lease = store.allocate()?;
        if lease.path().starts_with(package.canonicalize()?)
            || lease.path().starts_with(state.canonicalize()?)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invocation courier must be outside package and per-plugin state",
            ));
        }
        Ok(lease)
    }
}

#[derive(Debug)]
struct Owner {
    store: InvocationStore,
    id: String,
    path: PathBuf,
    identity: Identity,
    courier: Identity,
    pin: File,
    temporary: Mutex<Option<tempfile::TempDir>>,
}
impl Owner {
    fn may_remove(&self, container: &Path) -> io::Result<bool> {
        self.store.root.validate()?;
        Ok(filesystem::directory_identity(container)? == self.identity
            && filesystem::directory_identity(&self.path)? == self.courier
            && !filesystem::preserved(container)?)
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        if let Some(directory) = self
            .temporary
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            // Serialize the identity check, pin conversion and deletion with
            // resolve/reopen/allocation. flock upgrades may release a shared
            // lock transiently; never expose a path-reuse gap during Drop.
            if let Ok(held) = self.store.root.lock_for_drop() {
                #[cfg(test)]
                AFTER_DROP_LOCK.with(|hook| {
                    if let Some(hook) = hook.borrow_mut().take() {
                        hook();
                    }
                });
                if self.may_remove(directory.path()).unwrap_or(false)
                    && filesystem::lock_pin(&self.pin, true).is_ok()
                {
                    drop(directory);
                    // No durable retirement claim exists for an unpreserved
                    // ephemeral allocation. Do not serialize parent fsync here.
                    drop(held);
                    let _ = self.pin.unlock();
                    return;
                }
            }
            // Busy owner, reopened pin or changed identity forbids removal.
            // The initial durable receipt keeps the allocation reachable.
            let _ = directory.keep();
        }
        // Release this owner's kernel pin explicitly so an unrelated concurrent
        // fork() briefly holding a cloexec duplicate of this fd cannot keep the
        // flock alive past Owner::drop(). Independent reopen() owners hold
        // separate open file descriptions and remain locked.
        let _ = self.pin.unlock();
    }
}

/// Bounded private filesystem handoff, not a native cleanup engine.
#[derive(Clone, Debug)]
pub struct InvocationStore {
    root: Arc<Root>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    id: String,
    root: Identity,
    directory: Identity,
    courier: Identity,
    path: PathBuf,
    pin: Identity,
    generation: u64,
    evidence: Option<String>,
}

/// Opaque exact snapshot. Cannot be constructed from plugin input or deserialized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvocationReceipt {
    root: PathBuf,
    record: Record,
}
impl InvocationReceipt {
    /// Local inspection key; not a native resource identity.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.record.id
    }
    /// Original captured absolute courier path.
    #[must_use]
    pub fn invocation_path(&self) -> PathBuf {
        self.record.path.clone()
    }
    /// Host-owned opaque evidence. None is not a claim that native work is running.
    #[must_use]
    pub fn evidence(&self) -> Option<&str> {
        self.record.evidence.as_deref()
    }
}

/// One bounded inspection result, including corrupt/incomplete allocations.
#[derive(Clone, Debug)]
pub struct InvocationEntry {
    /// Captured local key (unrecognized filesystem names are diagnostic only).
    pub id: String,
    /// Valid bounded receipt, if readable.
    pub receipt: Option<InvocationReceipt>,
    /// True only for a previously explicitly resolved cleanup tombstone.
    pub resolved: bool,
    /// Factual refusal, never fabricated native state.
    pub diagnostic: Option<String>,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn valid_id(id: &str) -> bool {
    id.strip_prefix("inv-").is_some_and(|suffix| {
        suffix.len() == 16 && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}
fn evidence(value: &str) -> io::Result<String> {
    if value.len() > MAX_INVOCATION_EVIDENCE_BYTES {
        return Err(invalid("invocation evidence exceeds byte limit"));
    }
    Ok(value.to_owned())
}

#[cfg(test)]
thread_local! { static AFTER_DROP_LOCK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) }; }

#[cfg(all(test, unix))]
#[allow(clippy::expect_used)]
mod tests;

use super::{
    FILES, InvocationEntry, InvocationLease, InvocationReceipt, InvocationStore, MAX_INVOCATIONS,
    Owner, PIN, RECORD, RESOLVED, Record, evidence, filesystem as fs, invalid, valid_id,
};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

impl InvocationStore {
    /// Per-profile courier root, outside per-plugin persistent state.
    #[must_use]
    pub fn default_path() -> PathBuf {
        phux_config::instance::state_dir().join("plugin-invocations")
    }
    /// Open/create a private store; no native operations or cleanup are performed.
    /// # Errors
    /// Unsupported filesystem/platform, production guard, permissions or identity failure.
    pub fn open(root: &Path) -> io::Result<Self> {
        Ok(Self {
            root: Arc::new(fs::Root::open(root)?),
        })
    }

    fn reserve_directory(&self) -> io::Result<tempfile::TempDir> {
        let _held = self.root.lock()?;
        if self.names()?.len() >= MAX_INVOCATIONS {
            return Err(io::Error::other(
                "invocation capacity exhausted; resolve existing couriers before new admission",
            ));
        }
        let mut builder = tempfile::Builder::new();
        builder.prefix("inv-").rand_bytes(16);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let directory = builder.tempdir_in(&self.root.path)?;
        let id = directory
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("invalid invocation directory name"))?
            .to_owned();
        if self
            .root
            .path
            .join(format!("{RESOLVED}{id}"))
            .try_exists()?
        {
            return Err(invalid("invocation ID collides with unresolved cleanup"));
        }
        Ok(directory)
    }

    pub(super) fn allocate(&self) -> io::Result<InvocationLease> {
        // Reserve the bounded slot under the global lock, but do private fsync
        // work outside it. An incomplete slot is inspectable and never admitted.
        let directory = self.reserve_directory()?;
        let (path, pin) = prepare_files(directory.path())?;
        let record = Record::initial(directory.path(), &path, &pin, self.root.identity)?;
        let lease = InvocationLease(Arc::new(Owner {
            store: self.clone(),
            id: record.id.clone(),
            path,
            identity: record.directory,
            courier: record.courier,
            pin,
            temporary: Mutex::new(Some(directory)),
        }));
        // Install the pin-aware destructor before publication can expose the
        // initial record to another owner reopening it.
        fs::publish(&self.root.path.join(&record.id), &record)?;
        self.root.validate()?;
        fs::directory(&self.root.path)?.sync_all()?;
        Ok(lease)
    }

    /// Durably preserve this exact path BEFORE dispatching native creation.
    /// # Errors
    /// Foreign/replaced lease, already preserved receipt, evidence bound or I/O failure.
    /// Even ambiguous publication failure is inspectable; do not dispatch on Err.
    pub fn preserve(&self, lease: &InvocationLease, value: &str) -> io::Result<InvocationReceipt> {
        let value = evidence(value)?;
        let _held = self.root.lock()?;
        let mut record = self.checked_lease(lease)?;
        if record.evidence.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "invocation already preserved; update the current receipt",
            ));
        }
        // A shared durable latch protects even older independent owners created
        // by reopen(initial), not just this Arc's in-memory TempDir flag.
        fs::mark_preserved(&self.root.path.join(&record.id))?;
        let mut temporary = lease
            .0
            .temporary
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(directory) = temporary.take() {
            let _ = directory.keep();
        }
        drop(temporary);
        // The initial record was synced before admission. Revoke auto-removal
        // first: an interrupted replacement still leaves that reachable record.
        record.generation = next_generation(&record)?;
        record.evidence = Some(value);
        fs::publish(&self.root.path.join(&record.id), &record)?;
        Ok(self.receipt(record))
    }

    /// Compare-current replacement of host evidence; never retries native work.
    /// # Errors
    /// Stale/unpreserved/foreign receipt, evidence bound or filesystem failure.
    pub fn update(
        &self,
        receipt: &InvocationReceipt,
        value: &str,
    ) -> io::Result<InvocationReceipt> {
        let value = evidence(value)?;
        let _held = self.root.lock()?;
        let mut record = self.current(receipt)?;
        if record.evidence.is_none() {
            return Err(invalid("preserve a live lease before updating evidence"));
        }
        record.generation = next_generation(&record)?;
        record.evidence = Some(value);
        fs::publish(&self.root.path.join(&record.id), &record)?;
        Ok(self.receipt(record))
    }

    /// Bounded factual inspection; invalid entries remain visible, never evicted.
    /// # Errors
    /// Store busy/replaced/unreadable or filesystem entry count exceeds the bound.
    pub fn entries(&self) -> io::Result<Vec<InvocationEntry>> {
        let _held = self.root.lock()?;
        self.names()?
            .into_iter()
            .map(|name| {
                let (id, resolved) = name
                    .strip_prefix(RESOLVED)
                    .filter(|id| valid_id(id))
                    .map_or((name.as_str(), false), |id| (id, true));
                let record = self.read_record(id, resolved);
                let (receipt, diagnostic) = match record {
                    Ok(record) => {
                        let diagnostic = self
                            .validate_payload(&record, resolved)
                            .err()
                            .map(|error| error.to_string());
                        (Some(self.receipt(record)), diagnostic)
                    }
                    Err(error) => (None, Some(error.to_string())),
                };
                Ok(InvocationEntry {
                    id: id.to_owned(),
                    resolved,
                    receipt,
                    diagnostic,
                })
            })
            .collect()
    }

    /// Pin the same preserved/recovered directory, without copying or moving it.
    /// # Errors
    /// Stale/replaced/corrupt receipt or unavailable shared pin.
    pub fn reopen(&self, receipt: &InvocationReceipt) -> io::Result<InvocationLease> {
        let _held = self.root.lock()?;
        let record = self.current(receipt)?;
        let pin = self.pin(&record, false)?;
        Ok(InvocationLease(Arc::new(Owner {
            store: self.clone(),
            id: record.id.clone(),
            path: receipt.invocation_path(),
            identity: record.directory,
            courier: record.courier,
            pin,
            temporary: Mutex::new(None),
        })))
    }

    /// Release ONLY after host-proven exact retirement and all live pins dropped.
    /// # Errors
    /// `WouldBlock` while pinned; stale/foreign/replaced receipt or filesystem failure.
    /// No authority to terminate native executions is inferred from this receipt.
    pub fn resolve(&self, receipt: &InvocationReceipt) -> io::Result<()> {
        struct PinUnlock(std::fs::File);
        impl Drop for PinUnlock {
            fn drop(&mut self) {
                let _ = self.0.unlock();
            }
        }
        let held = self.root.lock()?;
        let record = self.current(receipt)?;
        let _pin = PinUnlock(self.pin(&record, true)?);
        let target = self.mark_resolved(&record, &held)?;
        std::fs::remove_dir_all(target)?;
        held.sync()
    }

    /// Resume data deletion only for an already explicitly resolved tombstone.
    /// # Errors
    /// Unknown/unsafe key, non-directory/symlink replacement, busy store or I/O error.
    pub fn finish_resolved(&self, id: &str) -> io::Result<()> {
        if !valid_id(id) {
            return Err(invalid("invalid resolved invocation key"));
        }
        let held = self.root.lock()?;
        let path = self.root.path.join(format!("{RESOLVED}{id}"));
        let _directory = fs::directory(&path)?;
        std::fs::remove_dir_all(path)?;
        held.sync()
    }

    fn mark_resolved(&self, record: &Record, held: &fs::Held<'_>) -> io::Result<PathBuf> {
        // Caller retains the exclusive live pin and serialized root lock.
        let source = self.root.path.join(&record.id);
        let target = self.root.path.join(format!("{RESOLVED}{}", record.id));
        if target.try_exists()? {
            return Err(invalid("resolved invocation tombstone already exists"));
        }
        std::fs::rename(source, &target)?;
        if fs::directory_identity(&target)? != record.directory {
            return Err(invalid("invocation changed identity during resolution"));
        }
        held.sync()?;
        #[cfg(test)]
        fs::fault(fs::PublishStage::Resolved)?;
        Ok(target)
    }

    fn checked_lease(&self, lease: &InvocationLease) -> io::Result<Record> {
        if lease.0.store.root.path != self.root.path {
            return Err(invalid("foreign invocation lease"));
        }
        let record = self.read_record(&lease.0.id, false)?;
        self.validate_payload(&record, false)?;
        let pin = fs::Identity::of(&lease.0.pin.metadata()?)?;
        if record.directory != lease.0.identity
            || record.courier != lease.0.courier
            || record.pin != pin
        {
            return Err(invalid("lease does not match captured directory/pin"));
        }
        Ok(record)
    }

    fn names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&self.root.path)?.take(MAX_INVOCATIONS + 1) {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        if names.len() > MAX_INVOCATIONS {
            return Err(invalid(
                "invocation store exceeds entry bound; refusing admission",
            ));
        }
        names.sort();
        Ok(names)
    }
    fn receipt(&self, record: Record) -> InvocationReceipt {
        InvocationReceipt {
            root: self.root.path.clone(),
            record,
        }
    }
    fn read_record(&self, id: &str, resolved: bool) -> io::Result<Record> {
        if !valid_id(id) {
            return Err(invalid("unrecognized invocation entry"));
        }
        let name = if resolved {
            format!("{RESOLVED}{id}")
        } else {
            id.to_owned()
        };
        let path = self.root.path.join(name);
        let identity = fs::directory_identity(&path)?;
        let record = fs::read(&path.join(RECORD))?;
        record.validate(id, self.root.identity, identity)?;
        Ok(record)
    }
    fn validate_payload(&self, record: &Record, resolved: bool) -> io::Result<()> {
        if record.path != self.root.path.join(&record.id).join(FILES) {
            return Err(invalid("invocation original absolute path changed"));
        }
        let name = if resolved {
            format!("{RESOLVED}{}", record.id)
        } else {
            record.id.clone()
        };
        let path = self.root.path.join(name);
        let _pin = Self::checked_pin(&path, record)?;
        if !resolved {
            Self::validate_courier(record, &path)?;
        }
        Ok(())
    }
    fn validate_courier(record: &Record, container: &Path) -> io::Result<()> {
        if record.evidence.is_some() && !fs::preserved(container)? {
            return Err(invalid("invocation preservation marker is missing"));
        }
        if fs::directory_identity(&container.join(FILES))? != record.courier {
            return Err(invalid("invocation courier changed identity"));
        }
        Ok(())
    }
    fn checked_pin(path: &Path, record: &Record) -> io::Result<std::fs::File> {
        let pin = fs::file(&path.join(PIN), false)?;
        if fs::Identity::of(&pin.metadata()?)? != record.pin {
            return Err(invalid("invocation pin changed identity"));
        }
        Ok(pin)
    }
    fn pin(&self, record: &Record, exclusive: bool) -> io::Result<std::fs::File> {
        let pin = Self::checked_pin(&self.root.path.join(&record.id), record)?;
        fs::lock_pin(&pin, exclusive)?;
        Ok(pin)
    }
    fn current(&self, receipt: &InvocationReceipt) -> io::Result<Record> {
        if receipt.root != self.root.path {
            return Err(invalid("receipt belongs to another invocation store"));
        }
        let record = self.read_record(receipt.id(), false)?;
        self.validate_payload(&record, false)?;
        if record != receipt.record {
            return Err(invalid("invocation receipt is stale or replaced"));
        }
        Ok(record)
    }
}
fn prepare_files(container: &Path) -> io::Result<(PathBuf, std::fs::File)> {
    let path = container.join(FILES);
    fs::make_directory(&path)?;
    let pin = fs::file(&container.join(PIN), true)?;
    fs::lock_pin(&pin, false)?;
    pin.sync_all()?;
    fs::directory(&path)?.sync_all()?;
    Ok((path, pin))
}
impl Record {
    fn initial(
        container: &Path,
        path: &Path,
        pin: &std::fs::File,
        root: fs::Identity,
    ) -> io::Result<Self> {
        let id = container
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("invalid invocation directory name"))?
            .to_owned();
        Ok(Self {
            version: 1,
            id,
            root,
            directory: fs::directory_identity(container)?,
            courier: fs::directory_identity(path)?,
            path: path.to_owned(),
            pin: fs::Identity::of(&pin.metadata()?)?,
            generation: 0,
            evidence: None,
        })
    }
    fn validate(&self, id: &str, root: fs::Identity, directory: fs::Identity) -> io::Result<()> {
        if self.version != 1 || self.id != id || self.root != root || self.directory != directory {
            return Err(invalid("invocation receipt identity/version mismatch"));
        }
        if let Some(value) = &self.evidence {
            let _ = evidence(value)?;
        }
        Ok(())
    }
}
fn next_generation(record: &Record) -> io::Result<u64> {
    record
        .generation
        .checked_add(1)
        .ok_or_else(|| invalid("invocation receipt generation exhausted"))
}

//! No key goes that an entry names.

use std::path::{Path, PathBuf};

use super::identity::{ClientIdentityFiles, HeldIdentity, WorkloadEnrollment};
use super::renewal::{files_of, waiting_key};

/// What settling takes away: files here, and credentials on the other computer.
pub(crate) struct Going {
    files: Vec<PathBuf>,
    credentials: Vec<String>,
}

impl Going {
    /// The key that nothing is going to name.
    pub(crate) fn unrecorded(fresh: &ClientIdentityFiles) -> Self {
        Self {
            files: vec![fresh.certificate.clone(), fresh.private_key.clone()],
            credentials: fresh.credential_id.iter().cloned().collect(),
        }
    }

    /// What `fresh` replaces: the key `held`, and one that still waits for its place.
    pub(crate) fn replaced(
        held: &HeldIdentity,
        fresh: &ClientIdentityFiles,
        workload: &WorkloadEnrollment<'_>,
    ) -> Self {
        let (dir, name) = (workload.dir, workload.name);
        let mut files = held.enrolled_files(dir, name);
        // It is taken back there, also where its file is a person's own and stays.
        files.extend(held.certificate.clone());
        let mut credentials: Vec<_> = held.credential_id(dir, name).into_iter().collect();
        if let Some(id) = waiting_key(dir, name) {
            let waits = files_of(dir, name, &id);
            files.extend([waits.certificate, waits.private_key]);
            credentials.push(id);
        }
        let stays = [&fresh.certificate, &fresh.private_key];
        files.retain(|file| !stays.iter().any(|stays| is_same(file, stays)));
        credentials.retain(|id| fresh.credential_id.as_ref() != Some(id));
        Self { files, credentials }
    }

    /// Refuse while an entry names any of it, whatever it calls the file.
    pub(crate) fn is_free(&self) -> Result<(), String> {
        let config = phux_config::loader::load().map_err(|why| why.to_string())?;
        let remotes = config.remote.iter();
        let remotes = remotes.map(|one| (&one.name, &one.client_cert, &one.client_key));
        let linked = config.satellites.iter();
        let linked = linked.map(|one| (&one.name, &one.client_cert, &one.client_key));
        let mut all = remotes.chain(linked);
        let user = all.find(|(_, cert, key)| self.has(cert.as_deref(), key.as_deref()));
        user.map_or(Ok(()), |(name, ..)| {
            Err(format!("the entry {name} names a key that would go"))
        })
    }

    /// Whether the entry with these files needs something of it. A certificate
    /// may be a copy.
    fn has(&self, cert: Option<&Path>, key: Option<&Path>) -> bool {
        let mut named = cert.into_iter().chain(key);
        named.any(|named| self.files.iter().any(|file| is_same(file, named)))
            || cert
                .and_then(phux_edge::workload::stored_credential_id)
                .is_some_and(|id| self.credentials.contains(&id))
    }
}

/// Refuse unless the entry `name` names the certificate of `fresh`.
pub(crate) fn is_recorded(name: &str, fresh: &ClientIdentityFiles) -> Result<(), String> {
    let config = phux_config::loader::load().map_err(|why| why.to_string())?;
    let entry = config.remote.iter().find(|entry| entry.name == name);
    let named = entry.and_then(|entry| entry.client_cert.as_deref());
    if named.is_some_and(|named| is_same(named, &fresh.certificate)) {
        return Ok(());
    }
    Err(format!(
        "the entry {name} does not name the new certificate"
    ))
}

/// Whether both are one file, also through a link or another spelling.
fn is_same(one: &Path, other: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().ok();
    one == other || real(one).is_some_and(|one| Some(one) == real(other))
}

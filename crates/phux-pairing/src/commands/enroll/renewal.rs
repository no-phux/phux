//! A new key for this computer on another one, over ssh, with the rights of the
//! old one.
//!
//! The other computer signs the new key first and lets nobody in with it. Its
//! files wait here, and a [`Waiting`] names them, until it has the old one's
//! place there (`phux workload renew`). Only then does the entry name it. So
//! whatever breaks off in between, the next renewal can finish it.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read as _, Seek as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use phux_edge::workload::{is_canonical_credential_id, stored_leaf_pem};

use super::events::{EnrollEvent, Retired};
use super::flow::FarHost;
use super::identity::{
    CERT_EXTENSION, ClientIdentityFiles, HeldIdentity, KEY_EXTENSION, WorkloadEnrollment,
    is_enrolled_file,
};
use super::pair::json_document_in;
use super::ssh::{SSH_FAILED, SshOutput, ssh_run_with_stdin};
use super::workload::{Settlement, accept_and_store, identity_stem, valid_name};

/// A new key that may not have its place yet: the file `NAME.renewal`, with the
/// id of the old key and of the new one. Whoever renews holds its lock.
pub(crate) struct Waiting {
    file: File,
    path: PathBuf,
}

fn path_of(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.renewal"))
}

/// Whether the renewal of `name` broke off, so that another one finishes it.
pub(crate) fn is_unfinished(dir: &Path, name: &str) -> bool {
    fs::metadata(path_of(dir, name)).is_ok_and(|file| file.len() > 0)
}

impl Waiting {
    /// Begin to renew `name`, once nobody else does.
    pub(crate) fn begin(dir: &Path, name: &str) -> io::Result<Self> {
        // It becomes the name of a file.
        valid_name(name).map_err(io::Error::other)?;
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let path = path_of(dir, name);
        loop {
            let mut options = OpenOptions::new();
            options.read(true).write(true).create(true).mode(0o600);
            let file = options.open(&path)?;
            file.lock()?;
            // Whoever had it before may have finished, and removed it.
            if file.metadata()?.nlink() > 0 {
                return Ok(Self { file, path });
            }
        }
    }

    /// Let nobody renew `name` for now, once nobody does. What has no valid name
    /// is never renewed.
    pub(crate) fn hold(dir: &Path, name: &str) -> io::Result<Option<Self>> {
        if valid_name(name).is_err() {
            return Ok(None);
        }
        Self::begin(dir, name).map(Some)
    }

    /// Whether it is the one of `name` as well: on most Macs `Box` and `box` are
    /// one file. To begin that one would wait for this one for ever.
    pub(crate) fn is_also(&self, dir: &Path, name: &str) -> bool {
        let there = fs::metadata(path_of(dir, name)).ok();
        let held = self.file.metadata().ok();
        there
            .zip(held)
            .is_some_and(|(there, held)| (there.dev(), there.ino()) == (held.dev(), held.ino()))
    }

    /// The same for the name `to`, with files of its own. Both are there until
    /// one of them is [forgotten](Self::forget).
    pub(crate) fn also_as(&mut self, dir: &Path, name: &str, to: &str) -> io::Result<Self> {
        let mut other = Self::begin(dir, to)?;
        if let Some((old, new)) = self.ids() {
            let (files, to_files) = (files_of(dir, name, &new), files_of(dir, to, &new));
            for (from, to) in [
                (&files.certificate, &to_files.certificate),
                (&files.private_key, &to_files.private_key),
            ] {
                // One that is lost already keeps nobody from the new name.
                let is_lost = !from.exists();
                if let Err(error) = fs::hard_link(from, to)
                    && !is_lost
                    && error.kind() != io::ErrorKind::AlreadyExists
                {
                    to_files.discard_if_fresh();
                    return Err(error);
                }
            }
            other.waits(&old, &to_files)?;
        }
        Ok(other)
    }

    /// Remove it and the files of the key that waits, and give that key's id.
    pub(crate) fn forget(mut self, dir: &Path, name: &str) -> Option<String> {
        let (_, new) = self.ids()?;
        files_of(dir, name, &new).discard_if_fresh();
        self.is_over();
        Some(new)
    }

    /// The old key and the new one, if one waits.
    pub(crate) fn ids(&mut self) -> Option<(String, String)> {
        let mut text = String::new();
        self.file.rewind().ok()?;
        self.file.read_to_string(&mut text).ok()?;
        let (old, new) = text.trim_end().split_once('\n')?;
        let are_ids = is_canonical_credential_id(old) && is_canonical_credential_id(new);
        are_ids.then(|| (old.to_owned(), new.to_owned()))
    }

    /// From here on `new` waits for the place of `old`.
    pub(crate) fn waits(&mut self, old: &str, new: &ClientIdentityFiles) -> io::Result<()> {
        let new = new.credential_id.as_deref().unwrap_or_default();
        self.file.rewind()?;
        self.file.set_len(0)?;
        self.file.write_all(format!("{old}\n{new}\n").as_bytes())?;
        self.file.sync_all()
    }

    /// Nothing waits any more.
    pub(crate) fn is_over(&self) {
        let _ = self.file.set_len(0);
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if self.file.metadata().is_ok_and(|file| file.len() == 0) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// The files of the key `id`, which waits.
pub(crate) fn files_of(dir: &Path, name: &str, id: &str) -> ClientIdentityFiles {
    let stem = identity_stem(name, id);
    ClientIdentityFiles {
        certificate: dir.join(format!("{stem}{CERT_EXTENSION}")),
        private_key: dir.join(format!("{stem}{KEY_EXTENSION}")),
        credential_id: Some(id.to_owned()),
        fresh: true,
    }
}

/// Whether the entry `name` names `certificate`.
pub(crate) fn names(name: &str, certificate: &Path) -> Result<bool, String> {
    let config = phux_config::loader::load().map_err(|why| why.to_string())?;
    let entry = config.remote.iter().find(|entry| entry.name == name);
    Ok(entry.and_then(|entry| entry.client_cert.as_deref()) == Some(certificate))
}

/// Refuse what would take the certificate `old` from an entry that needs it:
/// `name` has to name `fresh`, and no linked computer `old`.
pub(crate) fn is_replaced(name: &str, old: Option<&Path>, fresh: &Path) -> Result<(), String> {
    if !names(name, fresh)? {
        return Err(format!(
            "the entry {name} does not name the new certificate"
        ));
    }
    let Some(old) = old else { return Ok(()) };
    let real = |path: &Path| path.canonicalize().ok();
    let is_old =
        |named: &Path| named == old || real(named).is_some_and(|named| Some(named) == real(old));
    let config = phux_config::loader::load().map_err(|why| why.to_string())?;
    let mut linked = config.satellites.into_iter();
    let user = linked.find(|linked| linked.client_cert.as_deref().is_some_and(is_old));
    user.map_or(Ok(()), |linked| {
        Err(format!(
            "the linked computer {} still names the old certificate",
            linked.name
        ))
    })
}

/// The pair with the certificate `path`, if an enrollment wrote it for `name`.
pub(crate) fn enrolled_pair(dir: &Path, name: &str, path: &Path) -> Option<ClientIdentityFiles> {
    is_enrolled_file(path, dir, name, CERT_EXTENSION).then(|| ClientIdentityFiles {
        fresh: true,
        ..ClientIdentityFiles::existing(path, &path.with_extension("key"))
    })
}

/// Take back a key that waits and that nothing is going to name. It may have
/// got its place there without this computer hearing of it.
pub(crate) fn give_up(
    far: &FarHost<'_>,
    workload: &WorkloadEnrollment<'_>,
    on_event: &mut dyn FnMut(EnrollEvent),
) {
    if !is_unfinished(workload.dir, workload.name) {
        return;
    }
    let Ok(mut waiting) = Waiting::begin(workload.dir, workload.name) else {
        return;
    };
    if let Some((_, new)) = waiting.ids() {
        if far.retire(&new, Retired::Unrecorded, on_event) == Some(false) {
            return;
        }
        files_of(workload.dir, workload.name, &new).discard_if_fresh();
    }
    waiting.is_over();
}

/// Make a key here and have it signed for the credential `previous`, whose
/// certificate is `old`. Nothing changes there.
pub(crate) fn sign_renewal(
    far: &FarHost<'_>,
    workload: &WorkloadEnrollment<'_>,
    previous: &str,
    old: &Path,
) -> Result<ClientIdentityFiles, String> {
    valid_name(workload.name)?;
    let request = workload.client_request()?;
    let signed = renew(far, previous, request.csr_pem(), old)?;
    if !signed.status.success() {
        return Err(why(&signed).0);
    }
    accept_and_store(&request, &signed.stdout, "renew", workload)
}

/// Why the new key is not known to have its place.
pub(crate) enum NotPlaced {
    /// The other computer said no, and the old one is good still.
    Refused(String),
    /// Nobody knows. Asking again settles it.
    Unknown(String),
}

/// Let the key in `fresh` take the place of `previous` there, whose certificate
/// is `old`.
pub(crate) fn take_place(
    far: &FarHost<'_>,
    previous: &str,
    old: &Path,
    fresh: &ClientIdentityFiles,
) -> Result<(), NotPlaced> {
    let unknown = NotPlaced::Unknown;
    let chain = fs::read_to_string(&fresh.certificate)
        .map_err(|error| unknown(format!("the new certificate can't be read: {error}")))?;
    let mut taken = renew(far, previous, &chain, old).map_err(unknown)?;
    let is_unheard = taken.status.code() == Some(SSH_FAILED);
    if is_unheard {
        // Its answer may be lost and not the request. Twice is as good as once.
        taken = renew(far, previous, &chain, old).map_err(unknown)?;
    }
    if taken.status.success() {
        return Ok(());
    }
    match why(&taken) {
        (why, true) if !is_unheard => Err(NotPlaced::Refused(why)),
        (why, _) => Err(unknown(why)),
    }
}

/// Remove the files of the key that was replaced.
pub(crate) fn forget_replaced(
    previous: String,
    held: &HeldIdentity,
    fresh: &ClientIdentityFiles,
    workload: &WorkloadEnrollment<'_>,
) -> Settlement {
    held.remove_enrolled_but(fresh, workload);
    Settlement {
        previous_credential_id: Some(previous),
        previous_revoked: Some(true),
    }
}

fn renew(far: &FarHost<'_>, previous: &str, new: &str, old: &Path) -> Result<SshOutput, String> {
    let old = stored_leaf_pem(old).ok_or("the certificate here can't be read")?;
    let argv = [far.remote_phux, "workload", "renew", previous, "--json"];
    let stdin = format!("{}\n{old}", new.trim_end());
    ssh_run_with_stdin(far.ssh_host, &argv, stdin.as_bytes())
}

/// What went wrong there, and whether phux itself said so.
fn why(output: &SshOutput) -> (String, bool) {
    let refused = json_document_in(&output.stderr, |value| value["error"].is_object());
    let said = refused.and_then(|refused| refused["error"]["message"].as_str().map(str::to_owned));
    let is_said = said.is_some();
    let why = said.unwrap_or_else(|| output.failure_detail());
    (
        format!("`phux workload renew` failed there: {why}"),
        is_said,
    )
}

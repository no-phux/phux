//! `phux host renew` and `phux host upgrade`.

use std::path::PathBuf;
use std::process::ExitCode;

use super::super::enroll::{
    self, CertificateStatus, ClientIdentityFiles, EnrollEvent, FarHost, HeldIdentity, NotPlaced,
    Waiting, WorkloadEnrollment,
};
use super::super::json_err::{self, CliError, codes};
use super::super::remote::{self, RemoteEntry};
use super::super::remote_target::{QuicUpgrade, upgrade_to_quic};

use super::HostRole;
use super::add::{registry_failure, reject_entry};
use super::enrollment::{EnrollmentReport, PreviousEnrollment};
use super::hub::give_hub;
use super::list::{HostRow, row_json};
use super::manage::find_host;

/// `phux host renew NAME`: a new key for a remote that was added over ssh, with
/// the rights of the one it has.
///
/// The far host signs it, it takes the old one's place there, and only then does
/// the entry name it. The signed pair waits in files of its own until then, so
/// when that breaks off, the next renewal finishes it and begins no other. The
/// new certificate must come from the authority that issued the held one, so a
/// destination that reaches a different machine changes nothing.
/// `--hardware-key` makes the new key in this machine's hardware; the file
/// key it replaces is removed with the rest of the old pair.
pub(super) fn run_renew(name: &str, remote_phux: &str, hardware_key: bool, json: bool) -> ExitCode {
    let renewed = renewed(name, remote_phux, hardware_key).and_then(|renewed| {
        // One that waited was not asked to be in hardware.
        let is_other = hardware_key && !enroll::is_hardware_key(Some(&renewed.fresh.private_key));
        if is_other {
            self::renewed(name, remote_phux, hardware_key)
        } else {
            Ok(renewed)
        }
    });
    let renewed = match renewed {
        Ok(renewed) => renewed,
        Err((err, code)) => return json_err::emit(json, &err, code),
    };
    if !json {
        let credential_id = renewed.fresh.credential_id.unwrap_or_default();
        EnrollEvent::CertificateEnrolled { credential_id }.report_progress(name);
    }
    let enrollment = EnrollmentReport {
        status: CertificateStatus::Enrolled,
        settlement: renewed.settlement,
        warnings: Vec::new(),
    };
    report_renewed(&HostRow::from_new_remote(renewed.new), &enrollment, json)
}

/// The entry with its new key.
struct Renewed {
    new: remote::NewRemote,
    fresh: ClientIdentityFiles,
    settlement: enroll::Settlement,
}

fn renewed(name: &str, remote_phux: &str, hardware_key: bool) -> Result<Renewed, (CliError, u8)> {
    let (plan, mut waiting) = RenewPlan::begin(name, hardware_key)?;
    let fresh = plan.new_key(remote_phux, hardware_key, &mut waiting);
    let finished = fresh.and_then(|fresh| plan.finish(fresh, &waiting));
    finished.map_err(|err| (err, 1))
}

/// Where the keys for other computers are.
fn remotes_dir() -> PathBuf {
    phux_config::instance::state_dir().join("remotes")
}

/// A key that has the place of `previous` there, and that the entry does not name
/// yet.
pub(crate) struct NewKey {
    pub(crate) fresh: ClientIdentityFiles,
    pub(crate) previous: String,
}

/// `phux host renew` up to the entry. It stays noted, so to ask again before
/// [`settle_renewed`] gives the same key.
pub(crate) fn new_key(
    name: &str,
    remote_phux: &str,
    hardware_key: bool,
) -> Result<NewKey, (CliError, u8)> {
    let (plan, mut waiting) = RenewPlan::begin(name, hardware_key)?;
    let fresh = plan.new_key(remote_phux, hardware_key, &mut waiting);
    let fresh = fresh.map_err(|err| (err, 1))?;
    Ok(NewKey {
        fresh,
        previous: plan.previous,
    })
}

/// The entry names the key that waited: forget the one before it. Without one
/// that waits there is nothing to do.
pub(crate) fn settle_renewed(name: &str) -> Result<enroll::Settlement, CliError> {
    let dir = remotes_dir();
    let mut waiting = Waiting::begin(&dir, name)
        .map_err(|why| registry_failure(format!("the renewal of {name} can't be read: {why}")))?;
    let Some((old, new)) = waiting.ids() else {
        return Ok(enroll::Settlement::default());
    };
    let (old_files, fresh) = (
        enroll::files_of(&dir, name, &old),
        enroll::files_of(&dir, name, &new),
    );
    let held = HeldIdentity {
        certificate: Some(old_files.certificate),
        private_key: Some(old_files.private_key),
    };
    let workload = held.replacement(&dir, name, false);
    enroll::is_recorded(name, &fresh)
        .and_then(|()| enroll::Going::replaced(&held, &fresh, &workload).is_free())
        .map_err(registry_failure)?;
    waiting.is_over();
    Ok(enroll::forget_replaced(old, &held, &fresh, &workload))
}

/// What `host renew` checked before touching the far host: the entry, the
/// identity it holds, and the authority that issued it.
struct RenewPlan {
    entry: RemoteEntry,
    /// The entry revalidated, so a bad field refuses before any ssh.
    current: remote::NewRemote,
    held: HeldIdentity,
    /// The certificate of the key it has.
    cert: PathBuf,
    /// The far host's id of the credential that gets a new key.
    previous: String,
    /// The CA fingerprint of the held certificate's chain, when it has one.
    authority: Option<String>,
}

impl RenewPlan {
    /// The entry as it is once nobody else renews it.
    fn begin(name: &str, hardware_key: bool) -> Result<(Self, Waiting), (CliError, u8)> {
        find_host(name, Some(HostRole::Remote), "renew")?;
        super::add::hardware_key_ready(hardware_key).map_err(|err| (err, 1))?;
        let waiting = Waiting::begin(&remotes_dir(), name).map_err(|error| {
            let why = format!("the renewal of {name} can't be noted: {error}");
            (registry_failure(why), 1)
        })?;
        // Read only now: whoever renewed it just before has changed the entry.
        Ok((Self::for_entry(name)?, waiting))
    }

    /// The key that waits, or a new one, once it has the old one's place there.
    fn new_key(
        &self,
        remote_phux: &str,
        hardware_key: bool,
        waiting: &mut Waiting,
    ) -> Result<ClientIdentityFiles, CliError> {
        // `--remote-phux` left at its default defers to the one the entry
        // recorded at enrollment.
        let remote_phux = if remote_phux == "phux" {
            self.entry.remote_phux()
        } else {
            remote_phux
        };
        let far = FarHost {
            ssh_host: &self.entry.ssh_destination(),
            remote_phux,
        };
        let dir = remotes_dir();
        // An entry already on a hardware key stays on one.
        let workload = self.held.replacement(&dir, &self.entry.name, hardware_key);
        self.takes_place(&far, &workload, waiting)
    }

    fn for_entry(name: &str) -> Result<Self, (CliError, u8)> {
        let entry = remote::find(name).ok_or_else(|| {
            (
                registry_failure(format!(
                    "{name} vanished from the registry",
                    name = crate::output::quoted(name)
                )),
                1,
            )
        })?;
        let refuse = |message: String, remedy: String| {
            Err((CliError::new(codes::REGISTRY, message, remedy), 2))
        };
        if !entry.is_by_ssh() {
            return refuse(
                format!("{name} was added by a link, and whoever made it said how long it lasts"),
                entry.new_key(),
            );
        }
        let held = PreviousEnrollment::of(&entry).held;
        let remotes_dir = phux_config::instance::state_dir().join("remotes");
        let previous = held.credential_id(&remotes_dir, name);
        let Some((previous, (cert, key))) = previous.zip(held.whole(&remotes_dir, name)) else {
            return refuse(
                format!("{name} has no workload client certificate to renew"),
                format!("`{}` enrolls one", entry.add_command()),
            );
        };
        let authority = held.authority(&remotes_dir, name);
        let current = remote::NewRemote::from_entry(&entry)
            .and_then(|entry| entry.with_client_identity(Some((&cert, &key))))
            .map_err(|err| (reject_entry(err), 2))?;
        Ok(Self {
            entry,
            current,
            held,
            cert,
            previous,
            authority,
        })
    }

    /// Finish the key that waits, or get a new one signed and let it take the
    /// old one's place. The entry changes last.
    fn takes_place(
        &self,
        far: &FarHost<'_>,
        workload: &WorkloadEnrollment<'_>,
        waiting: &mut Waiting,
    ) -> Result<ClientIdentityFiles, CliError> {
        let before = waiting.ids().filter(|(old, _)| *old == self.previous);
        let before = before.map(|(_, new)| enroll::files_of(workload.dir, workload.name, &new));
        if let Some(fresh) = before.as_ref().filter(|fresh| fresh.certificate.exists()) {
            match enroll::take_place(far, &self.previous, &self.cert, fresh) {
                Ok(()) => return Ok(fresh.clone()),
                Err(NotPlaced::Unknown(why)) => return Err(self.unfinished(&why)),
                // It is too late for that one. If the old key can still be
                // renewed, that one never had its place.
                Err(NotPlaced::Refused(_)) => {}
            }
        }
        let fresh = enroll::sign_renewal(far, workload, &self.previous, &self.cert)
            .map_err(|reason| self.failed(far, &reason))?;
        self.is_from_there(&fresh, far.ssh_host)
            .and_then(|()| {
                let noted = waiting.waits(&self.previous, &fresh);
                noted.map_err(|error| self.failed(far, &error.to_string()))
            })
            .inspect_err(|_| fresh.discard_if_fresh())?;
        if let Some(before) = before {
            before.discard_if_fresh();
        }
        match enroll::take_place(far, &self.previous, &self.cert, &fresh) {
            Ok(()) => Ok(fresh),
            Err(NotPlaced::Unknown(why)) => Err(self.unfinished(&why)),
            Err(NotPlaced::Refused(why)) => {
                fresh.discard_if_fresh();
                waiting.is_over();
                Err(self.failed(far, &why))
            }
        }
    }

    /// The new key has its place: name it in the entry, and forget the old one.
    fn finish(&self, fresh: ClientIdentityFiles, waiting: &Waiting) -> Result<Renewed, CliError> {
        // Whoever changed it by hand meanwhile has the last word.
        let entry = remote::find(&self.entry.name);
        if entry.is_none_or(|entry| entry.client_cert != self.entry.client_cert) {
            return Err(self.unfinished("its entry was changed or removed meanwhile"));
        }
        let pair = (fresh.certificate.as_path(), fresh.private_key.as_path());
        let new = self.current.clone().with_client_identity(Some(pair));
        let new = new.map_err(|why| self.unfinished(&why))?;
        remote::add_or_update(&new).map_err(|why| self.unfinished(&why))?;
        waiting.is_over();
        give_hub(Some(&self.cert), &fresh);
        let dir = remotes_dir();
        let workload = self.held.replacement(&dir, &self.entry.name, false);
        let settlement =
            enroll::forget_replaced(self.previous.clone(), &self.held, &fresh, &workload);
        Ok(Renewed {
            new,
            fresh,
            settlement,
        })
    }

    /// It broke off where the new key may have its place there already.
    fn unfinished(&self, reason: &str) -> CliError {
        let name = &self.entry.name;
        CliError::new(
            codes::WORKLOAD,
            format!("the renewal for {name} is not finished: {reason}"),
            format!("`phux host renew {name}` finishes it; the new key is kept until then"),
        )
    }

    fn failed(&self, far: &FarHost<'_>, reason: &str) -> CliError {
        let (name, add) = (&self.entry.name, self.entry.add_command());
        let (ssh_host, remote_phux) = (far.ssh_host, far.remote_phux);
        CliError::new(
            codes::WORKLOAD,
            format!("could not renew the workload client certificate for {name}: {reason}"),
            format!(
                "the entry still presents its current certificate; check `ssh {ssh_host} {remote_phux} --version` and rerun `phux host renew {name}`, or add this computer anew with `{add}`"
            ),
        )
    }

    /// Refuse a certificate from another authority than the held one's.
    fn is_from_there(&self, fresh: &ClientIdentityFiles, ssh_host: &str) -> Result<(), CliError> {
        let issued_by = phux_edge::workload::stored_chain_authority(&fresh.certificate);
        if self.authority.is_none() || issued_by == self.authority {
            return Ok(());
        }
        let name = &self.entry.name;
        Err(CliError::new(
            codes::WORKLOAD,
            format!(
                "{ssh_host} issued the new certificate from a different workload authority than the one {name} holds; the entry is unchanged"
            ),
            format!(
                "check that `{ssh_host}` reaches the machine {name} dials, or set it up again with `phux host add`"
            ),
        ))
    }
}

/// The summary after `host renew`: the `"host"` and `"enrollment"` document
/// under `--json`, one line otherwise.
pub(super) fn report_renewed(row: &HostRow, enrollment: &EnrollmentReport, json: bool) -> ExitCode {
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "host": row_json(row),
            "enrollment": enrollment.to_json(row.client_cert.as_deref()),
        }));
    }
    let cert = row.client_cert.as_deref();
    let id = cert
        .and_then(phux_edge::workload::stored_credential_id)
        .unwrap_or_default();
    let until = cert
        .and_then(enroll::admission_ends)
        .map_or_else(String::new, |ends| {
            format!(", admitted until {}", enroll::calendar_date(ends))
        });
    outln!(
        "Renewed the workload client certificate for {}: {id}{until}",
        row.name
    );
    ExitCode::SUCCESS
}

/// `phux host upgrade [NAME]`: move every remote (or NAME) whose QUIC route
/// answers onto it, and report each one. Exits nonzero when a route that
/// should have answered did not, or its rewrite failed.
pub(super) fn run_upgrade(name: Option<&str>, json: bool) -> ExitCode {
    let entries = match remote::load_registry() {
        Ok(entries) => entries,
        Err(err) => return json_err::emit(json, &registry_failure(err), 1),
    };
    let mut picked = entries;
    if let Some(name) = name {
        picked.retain(|entry| entry.name == name);
        if picked.is_empty() {
            let err = CliError::new(
                codes::REGISTRY,
                format!(
                    "no remote host named {name}",
                    name = crate::output::quoted(name)
                ),
                "`phux host ls --role remote` lists remotes",
            );
            return json_err::emit(json, &err, 1);
        }
    }
    let deadline = enroll::probe_deadline();
    let results: Vec<(RemoteEntry, QuicUpgrade)> = picked
        .into_iter()
        .map(|entry| {
            let outcome = upgrade_to_quic(&entry, deadline);
            (entry, outcome)
        })
        .collect();
    let failed = results.iter().any(|(_, outcome)| {
        matches!(
            outcome,
            QuicUpgrade::Unreachable { .. } | QuicUpgrade::NotSaved { .. }
        )
    });
    if json {
        let hosts: Vec<_> = results
            .iter()
            .map(|(entry, outcome)| upgrade_json(entry, outcome))
            .collect();
        let written =
            crate::output::json(&serde_json::json!({"schema_version": 1, "hosts": hosts}));
        return if failed { ExitCode::FAILURE } else { written };
    }
    if results.is_empty() {
        outln!("no remote hosts registered; `phux host add HOST` adds one");
    } else {
        for (entry, outcome) in &results {
            outln!("{}", upgrade_line(entry, outcome));
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// One `host upgrade` result as a stable JSON object: `status` is
/// `upgraded`, `already_quic`, `no_route`, `unreachable`, or `not_saved`,
/// and `endpoint` is what the entry dials now.
pub(super) fn upgrade_json(entry: &RemoteEntry, outcome: &QuicUpgrade) -> serde_json::Value {
    let (status, endpoint, candidate, error) = match outcome {
        QuicUpgrade::AlreadyQuic => ("already_quic", entry.endpoint.as_str(), None, None),
        QuicUpgrade::NoRoute => ("no_route", entry.endpoint.as_str(), None, None),
        QuicUpgrade::Unreachable { candidate, error } => (
            "unreachable",
            entry.endpoint.as_str(),
            Some(candidate),
            Some(error),
        ),
        QuicUpgrade::NotSaved { candidate, error } => (
            "not_saved",
            entry.endpoint.as_str(),
            Some(candidate),
            Some(error),
        ),
        QuicUpgrade::Upgraded { to, .. } => ("upgraded", to.as_str(), Some(to), None),
    };
    serde_json::json!({
        "name": entry.name,
        "status": status,
        "previous_endpoint": entry.endpoint,
        "endpoint": endpoint,
        "candidate": candidate,
        "error": error,
    })
}

/// One `host upgrade` result for a person.
pub(super) fn upgrade_line(entry: &RemoteEntry, outcome: &QuicUpgrade) -> String {
    let name = &entry.name;
    let endpoint = &entry.endpoint;
    match outcome {
        QuicUpgrade::Upgraded { from, to } => format!("{name}: upgraded {from} -> {to}"),
        QuicUpgrade::AlreadyQuic => format!("{name}: already on QUIC ({endpoint})"),
        QuicUpgrade::NoRoute => format!(
            "{name}: no QUIC route to try from {endpoint}; `phux host add {name}` over ssh \
             pairs one"
        ),
        QuicUpgrade::Unreachable { candidate, error } => format!(
            "{name}: staying on {endpoint}; QUIC at {candidate} failed ({error}). \
             Check UDP {} is open to the host and that its server binds QUIC \
             (`phux doctor` there)",
            candidate.rsplit(':').next().unwrap_or("8788")
        ),
        QuicUpgrade::NotSaved { candidate, error } => format!(
            "{name}: QUIC at {candidate} answers, but the entry could not be rewritten: {error}"
        ),
    }
}

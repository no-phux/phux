//! `phux host renew` and `phux host upgrade`.

use std::process::ExitCode;

use super::super::enroll::{
    self, CertificateStatus, ClientIdentityFiles, EnrollEvent, FarHost, HeldIdentity,
    WorkloadEnrollment,
};
use super::super::json_err::{self, CliError, codes};
use super::super::remote::{self, RemoteEntry};
use super::super::remote_target::{QuicUpgrade, upgrade_to_quic};

use super::HostRole;
use super::add::{registry_failure, reject_entry};
use super::enrollment::{EnrollmentReport, PreviousEnrollment};
use super::list::{HostRow, row_json};
use super::manage::find_host;

/// `phux host renew NAME`: a new key for a remote that was added over ssh, with
/// the rights of the one it has.
///
/// The far host signs it, the entry is rewritten to the new pair, and only then
/// does the new key take the old one's place there. If that fails, the entry
/// goes back. The new certificate must come from the authority that issued the
/// held one, so a destination that reaches a different machine changes nothing.
/// `--hardware-key` makes the new key in this machine's hardware; the file
/// key it replaces is removed with the rest of the old pair.
pub(super) fn run_renew(name: &str, remote_phux: &str, hardware_key: bool, json: bool) -> ExitCode {
    let plan = match RenewPlan::for_entry(name) {
        Ok(plan) => plan,
        Err((err, code)) => return json_err::emit(json, &err, code),
    };
    if let Err(err) = super::add::hardware_key_ready(hardware_key) {
        return json_err::emit(json, &err, 1);
    }
    // `--remote-phux` left at its default defers to the one the entry
    // recorded at enrollment.
    let remote_phux = if remote_phux == "phux" {
        plan.entry.remote_phux()
    } else {
        remote_phux
    };
    let far = FarHost {
        ssh_host: &plan.entry.ssh_destination(),
        remote_phux,
    };
    let remotes_dir = phux_config::instance::state_dir().join("remotes");
    // An entry already on a hardware key stays on one.
    let workload = plan.held.replacement(&remotes_dir, name, hardware_key);
    let (new, fresh) = match plan.renew(&far, &workload) {
        Ok(renewed) => renewed,
        Err(err) => return json_err::emit(json, &err, 1),
    };
    if !json {
        let credential_id = fresh.credential_id.clone().unwrap_or_default();
        EnrollEvent::CertificateEnrolled { credential_id }.report_progress(name);
    }
    let settlement = enroll::forget_replaced(plan.previous, &plan.held, &fresh, &workload);
    let enrollment = EnrollmentReport {
        status: CertificateStatus::Enrolled,
        settlement,
        warnings: Vec::new(),
    };
    report_renewed(&HostRow::from_new_remote(new), &enrollment, json)
}

/// What `host renew` checked before touching the far host: the entry, the
/// identity it holds, and the authority that issued it.
struct RenewPlan {
    entry: RemoteEntry,
    /// The entry revalidated, so a bad field refuses before any ssh. What it
    /// goes back to when the new key does not get in.
    current: remote::NewRemote,
    held: HeldIdentity,
    /// The far host's id of the credential that gets a new key.
    previous: String,
    /// The CA fingerprint of the held certificate's chain, when it has one.
    authority: Option<String>,
}

impl RenewPlan {
    fn for_entry(name: &str) -> Result<Self, (CliError, u8)> {
        find_host(name, Some(HostRole::Remote), "renew")?;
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
            previous,
            authority,
        })
    }

    /// Get the new key signed, name it in the entry, and let it take the old
    /// one's place. After an error everything is as it was.
    fn renew(
        &self,
        far: &FarHost<'_>,
        workload: &WorkloadEnrollment<'_>,
    ) -> Result<(remote::NewRemote, ClientIdentityFiles), CliError> {
        let fresh = enroll::sign_renewal(far, workload, &self.previous)
            .map_err(|reason| self.failed(far, &reason))?;
        let new = self
            .record(&fresh, far.ssh_host)
            .inspect_err(|_| fresh.discard_if_fresh())?;
        if let Err(reason) = enroll::take_place(far, &self.previous, &fresh) {
            remote::add_or_update(&self.current).map_err(registry_failure)?;
            fresh.discard_if_fresh();
            return Err(self.failed(far, &reason));
        }
        Ok((new, fresh))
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

    /// Rewrite the entry to `fresh`, refusing a certificate from another
    /// authority than the held one's. Nothing is written on refusal.
    fn record(
        &self,
        fresh: &ClientIdentityFiles,
        ssh_host: &str,
    ) -> Result<remote::NewRemote, CliError> {
        let issued_by = phux_server::workload::stored_chain_authority(&fresh.certificate);
        if let Some(held) = &self.authority
            && issued_by.as_ref() != Some(held)
        {
            return Err(CliError::new(
                codes::WORKLOAD,
                format!(
                    "{ssh_host} issued the new certificate from a different workload authority than the one {} holds; the entry is unchanged",
                    self.entry.name
                ),
                format!(
                    "check that `{ssh_host}` reaches the machine {} dials, or set it up again with `phux host add`",
                    self.entry.name
                ),
            ));
        }
        let new = self
            .current
            .clone()
            .with_client_identity(Some((
                fresh.certificate.as_path(),
                fresh.private_key.as_path(),
            )))
            .map_err(reject_entry)?;
        remote::add_or_update(&new).map_err(registry_failure)?;
        Ok(new)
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
        .and_then(phux_server::workload::stored_credential_id)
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

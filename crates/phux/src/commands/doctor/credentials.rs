//! The client certificates of the computers that were added.

use super::Check;

/// Are the workload client certificates `phux host add` enrolled for this
/// machine's remotes good for a while yet? Reads only the public
/// certificates the `[[remote]]` entries name, never a key.
pub(super) fn check_client_certs() -> Check {
    match crate::commands::remote::load_registry() {
        Ok(entries) => client_certs_check(&entries, jiff::Timestamp::now().as_second()),
        Err(err) => Check::warn(
            "client-certs",
            format!("could not read the remote registry ({err})"),
            "fix the config (`phux config check`), then rerun `phux doctor`",
        ),
    }
}

/// The pure half of [`check_client_certs`]: a remote naming half an
/// identity, or a certificate that is unreadable, expired, or within the
/// renewal window, warns with the command that fixes it.
pub(super) fn client_certs_check(
    entries: &[crate::commands::remote::RemoteEntry],
    now: i64,
) -> Check {
    use crate::commands::enroll::{admission_ends, calendar_date, renewal_due};
    let mut due = Vec::new();
    let mut soonest: Option<i64> = None;
    let mut enrolled = 0_usize;
    for entry in entries {
        let name = &entry.name;
        match (entry.client_cert.as_deref(), entry.client_key.as_deref()) {
            (None, None) => {}
            (Some(cert), Some(_)) => {
                enrolled += 1;
                if let Some(detail) = renewal_due(cert, now) {
                    due.push((format!("{name}: {detail}"), entry.new_key_command()));
                } else if let Some(ends) = admission_ends(cert) {
                    soonest = Some(soonest.map_or(ends, |soonest| soonest.min(ends)));
                }
            }
            _ => due.push((
                format!("{name}: names only one of client-cert and client-key"),
                format!("phux host add {}", entry.ssh_destination()),
            )),
        }
    }
    if !due.is_empty() {
        let (details, remedies): (Vec<_>, Vec<_>) = due.into_iter().unzip();
        return Check::warn(
            "client-certs",
            format!("workload client certificate: {}", details.join("; ")),
            format!(
                "run `{}`; a paired server refuses an expired certificate",
                remedies.join("`, `")
            ),
        );
    }
    let presenting = if enrolled == 1 {
        "1 remote presents".to_owned()
    } else {
        format!("{enrolled} remotes present")
    };
    match soonest {
        None if enrolled == 0 => Check::pass(
            "client-certs",
            "no remote presents an enrolled workload client certificate",
        ),
        None => Check::pass(
            "client-certs",
            format!("{presenting} a workload client certificate"),
        ),
        Some(ends) => Check::pass(
            "client-certs",
            format!(
                "{presenting} a workload client certificate; the first expires {}",
                calendar_date(ends)
            ),
        ),
    }
}

#[cfg(test)]
mod tests;

//! The QUIC probe of a bootstrapped listener.

use phux_client_runtime::target::AuthorityPin;

use super::Report;
use crate::commands::attach::native::{DialPlan, RemoteCredentials, plan_quic_dial};
use crate::commands::enroll;

/// Go to the bootstrapped listener as far as the server's welcome, within the
/// probe deadline, which only a filtered path waits out.
pub(super) fn probe(
    rt: &tokio::runtime::Runtime,
    target: &str,
    report: &Report,
    identity: Option<phux_dial::TlsClientIdentity>,
) -> Result<DialPlan, String> {
    // The leaf pin arrived over ssh this second; nothing to learn.
    let authority = AuthorityPin::default();
    let credentials = RemoteCredentials {
        name: None,
        token: Some(report.token.clone()),
        cert_fingerprint: Some(report.cert_fingerprint.clone()),
        authority: authority.clone(),
        identity: identity.clone(),
    };
    let plan = plan_quic_dial(rt, target, credentials, None).map_err(|no| no.to_string())?;
    let pin = Some(&*report.cert_fingerprint);
    enroll::probe(target, &report.token, pin, &authority, identity)?;
    Ok(plan)
}

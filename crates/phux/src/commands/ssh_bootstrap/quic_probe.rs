//! The QUIC probe of a bootstrapped listener.

use phux_client::attach::connection::Connection;

use super::Report;

/// Connect to the bootstrapped listener within the probe deadline, which
/// only a filtered path waits out, as far as the server's welcome.
pub(super) fn probe(
    rt: &tokio::runtime::Runtime,
    target: &str,
    report: &Report,
    identity: Option<phux_dial::TlsClientIdentity>,
) -> Result<super::attach::native::DialPlan, String> {
    let plan = super::attach::native::plan_quic_dial(
        rt,
        target,
        super::attach::native::RemoteCredentials {
            name: None,
            token: Some(report.token.clone()),
            // The leaf pin arrived over ssh this second; nothing to learn.
            cert_fingerprint: Some(report.cert_fingerprint.clone()),
            authority: phux_client_runtime::target::AuthorityPin::default(),
            identity,
        },
        None,
    )
    .map_err(|refusal| refusal.to_string())?;
    let deadline = super::super::enroll::probe_deadline();
    let connected = rt.block_on(async {
        tokio::time::timeout(deadline, Connection::connect_dial(&plan.dial)).await
    });
    // Noted like every probe, for [`super::super::enroll::udp_unanswered`].
    match connected {
        Ok(Ok(_)) => {
            super::super::enroll::record_udp_probe(target, true);
            Ok(plan)
        }
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => {
            super::super::enroll::record_udp_probe(target, false);
            Err(format!(
                "no answer within {}s; is UDP filtered?",
                deadline.as_secs_f64()
            ))
        }
    }
}

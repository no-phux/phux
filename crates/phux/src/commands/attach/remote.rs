//! Remote attach execution and repair classification.
use std::process::ExitCode;

use phux_client::attach::{AttachError, Dial};
use phux_protocol::wire::frame::AttachTarget;

use super::native::{
    DialPlan, RelayHop, RemoteCredentials, plan_quic_dial, plan_ws_dial, reachability_hint,
};
use super::{asks, attach, finalize_recording};
use crate::commands::rec::RecordSpec;
use crate::commands::remote::{self as host_registry, Endpoint, RemoteEntry};
use crate::commands::remote_target::Stopped;

/// Attach to `session` there, or without one to the last.
pub(super) fn attach_remote(
    rt: &tokio::runtime::Runtime,
    dial: &Dial,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> Result<(), AttachError> {
    let target = session.map_or(AttachTarget::Last, AttachTarget::ByName);
    let result = rt.block_on(attach(dial, &target, rec, None));
    finalize_recording(rec);
    result
}

/// Turn a finished WebSocket attach into its exit code and repair hint,
/// reporting the ending.
fn report_ws_attach_outcome(
    result: Result<(), AttachError>,
    loopback: bool,
) -> RemoteAttachOutcome {
    let repair = remote_repair(&result);
    let code = match result {
        Ok(()) => ExitCode::SUCCESS,
        // It has been said.
        Err(AttachError::Disconnected) => ExitCode::FAILURE,
        Err(err) => {
            error!("WebSocket attach failed: {err}");
            if let Some(hint) = reachability_hint(&err, loopback) {
                hint!("{hint}");
            }
            ExitCode::FAILURE
        }
    };
    RemoteAttachOutcome { code, repair }
}

/// Classify a failed remote attach for the ssh repair rung: an unanswered
/// dial wants the server started, a refused one wants a re-pair, and
/// anything past the transport wants nothing.
pub(super) const fn remote_repair(result: &Result<(), AttachError>) -> Repair {
    match result {
        Err(AttachError::Unreachable(_)) => Repair::Start,
        Err(AttachError::Connect(_)) => Repair::RePair,
        _ => Repair::None,
    }
}
/// Attach over WebSocket to `phux server --listen`.
pub(crate) fn run_attach_ws(
    session: Option<String>,
    url: String,
    token: Option<String>,
    cert_fingerprint: Option<String>,
    tls_server_name: Option<String>,
    rec: Option<&RecordSpec>,
) -> ExitCode {
    let credentials = RemoteCredentials {
        name: None,
        token,
        cert_fingerprint,
        authority: phux_client_runtime::target::AuthorityPin::default(),
        identity: None,
    };
    run_attach_ws_outcome(session, url, credentials, tls_server_name, rec).code
}

fn run_attach_ws_outcome(
    session: Option<String>,
    url: String,
    credentials: RemoteCredentials,
    tls_server_name: Option<String>,
    rec: Option<&RecordSpec>,
) -> RemoteAttachOutcome {
    let DialPlan { dial, loopback } = match plan_ws_dial(url, credentials, tls_server_name) {
        Ok(plan) => plan,
        Err(refusal) => {
            return RemoteAttachOutcome::repairable(refusal.report_for_attach());
        }
    };

    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return RemoteAttachOutcome::terminal(code),
    };

    let result = attach_remote(&rt, &dial, session, rec);
    report_ws_attach_outcome(result, loopback)
}

/// Attach over QUIC to `HOST:PORT`. TLS trust keys on the
/// resolved address: `--cert-fingerprint` pins the leaf; loopback without a pin
/// skips verification; routable without a pin is refused. Through a relay
/// (`relay`) that pin is the relay's, and the server is verified end to end by
/// its CA.
#[allow(
    clippy::needless_pass_by_value,
    reason = "clap hands over the owned HOST:PORT value; a &str signature would only push the borrow into lib.rs's dispatch"
)]
pub(crate) fn run_attach_quic(
    session: Option<String>,
    target: String,
    token: Option<String>,
    cert_fingerprint: Option<String>,
    relay: Option<RelayHop>,
    rec: Option<&RecordSpec>,
) -> ExitCode {
    let server_name = relay.as_ref().map(|hop| hop.route.clone());
    let authority = relay.map_or_else(phux_client_runtime::target::AuthorityPin::default, |hop| {
        phux_client_runtime::target::AuthorityPin {
            ca: hop.ca,
            route: Some(hop.route),
        }
    });
    let credentials = RemoteCredentials {
        name: None,
        token,
        cert_fingerprint,
        authority,
        identity: None,
    };
    run_attach_quic_outcome(session, target, credentials, server_name, rec).code
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "the owned connection inputs move into the Dial on the successful path"
)]
fn run_attach_quic_outcome(
    session: Option<String>,
    target: String,
    credentials: RemoteCredentials,
    server_name: Option<String>,
    rec: Option<&RecordSpec>,
) -> RemoteAttachOutcome {
    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return RemoteAttachOutcome::terminal(code),
    };

    let plan = match plan_quic_dial(&rt, &target, credentials, server_name) {
        Ok(plan) => plan,
        Err(refusal) => {
            return RemoteAttachOutcome::repairable(refusal.report_for_attach());
        }
    };
    attach_quic_planned(&rt, plan, &target, session, rec)
}

/// Attach directly over iroh to endpoint `id`, the server verified end to
/// end against its pinned CA. Rides the same session loop as QUIC.
///
/// A failure is never repaired over ssh: that ladder installs a QUIC
/// listener or re-pairs onto one, and an iroh host has neither on purpose.
fn run_attach_iroh_outcome(
    session: Option<String>,
    id: &str,
    credentials: &RemoteCredentials,
    rec: Option<&RecordSpec>,
) -> RemoteAttachOutcome {
    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return RemoteAttachOutcome::terminal(code),
    };
    let plan = match super::native::plan_iroh_dial(id, credentials) {
        Ok(plan) => plan,
        Err(refusal) => return RemoteAttachOutcome::terminal(refusal.report_for_attach()),
    };
    let endpoint = format!("{}{id}", phux_client_runtime::target::IROH_SCHEME);
    let outcome = attach_quic_planned(&rt, plan, &endpoint, session, rec);
    RemoteAttachOutcome::terminal(outcome.code)
}

/// Attach over a planned QUIC dial on `rt`.
pub(crate) fn attach_quic_planned(
    rt: &tokio::runtime::Runtime,
    DialPlan { dial, loopback }: DialPlan,
    target: &str,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> RemoteAttachOutcome {
    let result = attach_remote(rt, &dial, session, rec);
    let repair = remote_repair(&result);
    let code = match result {
        Ok(()) => ExitCode::SUCCESS,
        // It has been said.
        Err(AttachError::Disconnected) => ExitCode::FAILURE,
        Err(err) => {
            error!("QUIC attach to {target} failed: {err}");
            if let Some(hint) = reachability_hint(&err, loopback) {
                hint!("{hint}");
            }
            ExitCode::FAILURE
        }
    };
    RemoteAttachOutcome { code, repair }
}
/// Result of a registered remote attach, including whether its saved route
/// failed early enough that ssh can repair it, and how.
pub(crate) struct RemoteAttachOutcome {
    pub(crate) code: ExitCode,
    pub(crate) repair: Repair,
}

/// Whether an ssh repair should follow a failed registered attach: only
/// failures establishing the saved transport authorize one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Repair {
    /// The attach got past the transport: nothing ssh can fix.
    None,
    /// Nobody answered at the saved route: the server is most likely
    /// stopped. Start it over ssh and dial again with the saved
    /// credentials; only re-pair if that still fails.
    Start,
    /// A host answered and refused the saved credentials, or the entry
    /// cannot be dialed as written: only a re-pair rewrites what is wrong.
    RePair,
}

impl RemoteAttachOutcome {
    const fn terminal(code: ExitCode) -> Self {
        Self {
            code,
            repair: Repair::None,
        }
    }

    const fn repairable(code: ExitCode) -> Self {
        Self {
            code,
            repair: Repair::RePair,
        }
    }
}

/// Attach to `computer` when the one here is 2.0: by the way that every verb
/// takes. Its server is started over ssh when it is `stopped`. `None`: it is 1.x.
#[cfg(feature = "line2")]
pub(crate) fn run_attach_two(
    computer: &str,
    session: Option<String>,
    stopped: Option<&Stopped>,
    rec: Option<&RecordSpec>,
) -> Option<ExitCode> {
    use phux_config::socket::{default_socket_path, is_line_two};

    is_line_two(&default_socket_path())
        .then(|| crate::commands::two::attach_there(computer, session, stopped, rec))
}

#[cfg(not(feature = "line2"))]
pub(crate) fn run_attach_two(
    _computer: &str,
    _session: Option<String>,
    _stopped: Option<&Stopped>,
    _rec: Option<&RecordSpec>,
) -> Option<ExitCode> {
    None
}

/// Attach through a registered `[[remote]]` entry. `ssh://`
/// re-execs `ssh -t HOST phux attach`; the session still lives on the remote
/// server.
pub(crate) fn run_attach_remote(
    entry: &RemoteEntry,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> ExitCode {
    run_attach_remote_outcome(entry, session, rec).code
}

/// [`run_attach_remote`] plus the early direct-route failure classification
/// the registered-host ladder uses to repair a cold host over ssh.
pub(crate) fn run_attach_remote_outcome(
    entry: &RemoteEntry,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> RemoteAttachOutcome {
    let endpoint = match Endpoint::parse(&entry.endpoint) {
        Ok(endpoint) => endpoint,
        Err(err) => {
            error!("remote {}: {err}", crate::output::quoted(&entry.name));
            return RemoteAttachOutcome::repairable(ExitCode::FAILURE);
        }
    };
    let session = session.or_else(|| entry.session.clone());
    asks::set_computer(&entry.name);

    let token = match host_registry::read_token(entry) {
        Ok(token) => token,
        Err(err) => {
            error!("remote {}: {err}", crate::output::quoted(&entry.name));
            return RemoteAttachOutcome::repairable(ExitCode::FAILURE);
        }
    };
    let identity = match entry.client_identity() {
        Ok(identity) => identity,
        Err(err) => {
            error!("{err}");
            return RemoteAttachOutcome::repairable(ExitCode::FAILURE);
        }
    };
    entry.warn_if_renewal_due();
    let credentials = RemoteCredentials {
        name: Some(entry.name.clone()),
        token,
        cert_fingerprint: entry.cert_fingerprint.clone(),
        authority: entry.authority_pin(),
        identity,
    };
    // A relay route rides the TLS server name; `None` keeps the
    // endpoint-derived default.
    let server_name = entry.tls_server_name.clone();

    match endpoint {
        Endpoint::Quic(target) => {
            run_attach_quic_outcome(session, target, credentials, server_name, rec)
        }
        Endpoint::Ws(url) => run_attach_ws_outcome(session, url, credentials, server_name, rec),
        Endpoint::Iroh(id) => run_attach_iroh_outcome(session, &id, &credentials, rec),
        // ADR-0120: bootstrap a direct QUIC attach over ssh first, and only
        // fall back to `exec`ing `ssh -t HOST phux attach` when that cannot
        // work. Only the direct path can carry a recording.
        // The bootstrapped listener is the host's own server, so it admits
        // the workload certificate `host add` enrolled there.
        Endpoint::Ssh(host) => RemoteAttachOutcome::terminal(crate::commands::ssh_bootstrap::run(
            crate::commands::ssh_bootstrap::SshAttach {
                destination: host,
                session,
                remote_phux: entry.remote_phux().to_owned(),
                udp_ports: None,
                identity: credentials.identity,
                rec,
            },
        )),
    }
}

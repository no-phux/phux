//! Attach to a server that is named by its address.
use std::process::ExitCode;

use phux_client::attach::{AttachError, Dial};
use phux_protocol::wire::frame::AttachTarget;

use super::native::{
    DialPlan, RelayHop, RemoteCredentials, plan_quic_dial, plan_ws_dial, reachability_hint,
};
use super::{attach, finalize_recording};
use crate::commands::rec::RecordSpec;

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

/// Turn a finished WebSocket attach into its exit code, reporting the
/// ending.
fn report_ws_attach_outcome(result: Result<(), AttachError>, loopback: bool) -> ExitCode {
    match result {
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
    run_attach_ws_outcome(session, url, credentials, tls_server_name, rec)
}

fn run_attach_ws_outcome(
    session: Option<String>,
    url: String,
    credentials: RemoteCredentials,
    tls_server_name: Option<String>,
    rec: Option<&RecordSpec>,
) -> ExitCode {
    let DialPlan { dial, loopback } = match plan_ws_dial(url, credentials, tls_server_name) {
        Ok(plan) => plan,
        Err(refusal) => {
            return refusal.report_for_attach();
        }
    };

    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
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
    run_attach_quic_outcome(session, target, credentials, server_name, rec)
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
) -> ExitCode {
    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };

    let plan = match plan_quic_dial(&rt, &target, credentials, server_name) {
        Ok(plan) => plan,
        Err(refusal) => {
            return refusal.report_for_attach();
        }
    };
    attach_quic_planned(&rt, plan, &target, session, rec)
}

/// Attach over a planned QUIC dial on `rt`.
pub(crate) fn attach_quic_planned(
    rt: &tokio::runtime::Runtime,
    DialPlan { dial, loopback }: DialPlan,
    target: &str,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> ExitCode {
    let result = attach_remote(rt, &dial, session, rec);
    match result {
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
    }
}

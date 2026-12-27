//! Thin headless upload consumer. File retention and replay belong to the managed helper.
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use phux_client::attach::{CertTrust, Dial};
use phux_client::selector;
use phux_client::upload::{UploadOutcome, UploadReceipt};
use phux_client_runtime::runtime::Target;
use phux_client_runtime::target::AuthorityPin;

use super::json_err::{self, codes};

/// Run `phux upload` as parsed.
pub(crate) fn run(args: crate::commands::UploadArgs, socket: Option<PathBuf>) -> ExitCode {
    let start = Instant::now();
    let crate::commands::UploadArgs {
        target: raw,
        file,
        extension,
        timeout,
        json,
        remote,
    } = args;
    if let Some(message) = source_error(&file, extension.as_deref()) {
        return fail(json, message, 2);
    }
    let selector = match selector::parse(&raw) {
        Ok(value) => value,
        Err(err) => {
            return json_err::Refusal::new(
                codes::INVALID_SELECTOR,
                err.to_string(),
                "use a headless target selector",
                2,
            )
            .emit(json);
        }
    };
    let deadline = start + timeout.get();
    let (rt, server, budget) = match remote.with_socket(socket).prepare_transfer(
        "upload",
        json,
        deadline,
        "upload deadline elapsed during server resolution; no transfer started",
        |message| fail(json, message, 1),
    ) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    let status = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + budget;
        let resolved =
            tokio::time::timeout_at(deadline, resolve_terminal(&server, &selector, &raw, json))
                .await;
        let terminal = match resolved {
            Ok(Ok(value)) => value,
            Ok(Err(code)) => return code,
            Err(_) => {
                return fail(
                    json,
                    "upload deadline elapsed during target resolution; no transfer started",
                    1,
                );
            }
        };
        // Do not timeout/cancel the helper: it must close its runtime and return an unknown receipt.
        match phux_client::upload::upload_file(
            managed_target(server.dial()),
            terminal,
            file,
            extension,
            deadline.saturating_duration_since(tokio::time::Instant::now()),
        )
        .await
        {
            Ok(receipt) => print_receipt(&receipt, json),
            Err(err) => fail(json, &err.to_string(), 1),
        }
    });
    // A cancelled local reader may still be running; it cannot connect or upload.
    rt.shutdown_background();
    status
}

async fn resolve_terminal(
    server: &super::server_target::ServerTarget,
    selector: &selector::Selector,
    raw: &str,
    json: bool,
) -> Result<phux_protocol::ResourceId, ExitCode> {
    let mut conn = server
        .connect()
        .await
        .map_err(|err| server.report_unreachable(json, &err, "upload"))?;
    let view = phux_client::state::get_state_on(&mut conn)
        .await
        .map_err(|err| server.report_unreachable(json, &err, "upload"))?;
    let candidates = phux_client::state::resolve_targets_on(&mut conn, selector, view.snapshot())
        .await
        .map_err(|err| super::report_agent_resolve_error(json, &err, true))?;
    drop(conn);
    Ok(pick_upload_terminal(&view, selector, &candidates, raw, json)?.id)
}

/// The one terminal `raw` (parsed as `selector`) names among `candidates`:
/// refused when a tag is ambiguous, nothing matches, or the pick is not a
/// terminal an upload can land in.
pub(super) fn pick_upload_terminal(
    view: &phux_client::state::StateView,
    selector: &selector::Selector,
    candidates: &[phux_protocol::ResourceId],
    raw: &str,
    json: bool,
) -> Result<selector::Resolved, ExitCode> {
    if let Some(message) = selector::ambiguous_tag(selector, candidates, view.snapshot()) {
        return Err(super::ambiguous_target(message).emit(json));
    }
    let picked = selector::pick_target_pane(candidates, &view.snapshot().focused_resource)
        .ok_or_else(|| {
            let miss = selector::Miss::new(selector, view.snapshot(), view.degradation().clone());
            super::partial::target_miss_keeping_status(Some(raw), &miss).emit(json)
        })?;
    let resolved = selector::Resolved::in_snapshot(view.snapshot(), picked);
    phux_client::read::require_terminal(phux_client::read::Verb::Upload, &resolved)
        .map_err(|err| super::read_kind::wrong_kind(json, &err))?;
    Ok(resolved)
}

/// The file path or the extension is not one an upload can start with.
pub(crate) fn source_error(
    file: &std::path::Path,
    extension: Option<&str>,
) -> Option<&'static str> {
    let bad_ext = extension.is_some_and(|ext| {
        ext.is_empty() || ext.len() > 16 || !ext.bytes().all(|byte| byte.is_ascii_alphanumeric())
    });
    (file.as_os_str().is_empty() || bad_ext).then_some(
        "the file path must not be empty and extension must be 1–16 ASCII alphanumeric characters",
    )
}

pub(crate) fn print_receipt(receipt: &UploadReceipt, json: bool) -> ExitCode {
    let completed = receipt.outcome == UploadOutcome::Completed;
    if json {
        let document = phux_client::upload::UploadDocument {
            schema_version: phux_client::agent::document::V1,
            receipt,
        };
        outln!("{}", serde_json::json!(document));
    } else if let Some(path) = &receipt.path {
        outln!("{path}");
    }
    if completed {
        ExitCode::SUCCESS
    } else {
        let outcome = match receipt.outcome {
            phux_client::upload::UploadOutcome::Refused => "refused",
            _ => "outcome unknown",
        };
        warn!(
            "upload {outcome}: {}; do not blindly retry",
            receipt.message
        );
        ExitCode::FAILURE
    }
}

fn fail(json: bool, message: &str, status: u8) -> ExitCode {
    json_err::Refusal::new(
        codes::TRANSPORT,
        message,
        "check the local file and target; do not blindly retry a started transfer",
        status,
    )
    .emit(json)
}

/// Adapt the already validated headless dial without resolving/pairing a second time.
pub(super) fn managed_target(dial: Dial) -> Target {
    let (mut target, trust) = match dial {
        Dial::Uds(path) => return Target::uds(path),
        Dial::Ssh {
            destination,
            remote_phux,
            askpass,
            ..
        } => {
            let mut target = Target::ssh(destination, remote_phux);
            target.ssh_askpass = askpass;
            return target;
        }
        #[cfg(all(unix, feature = "line2"))]
        Dial::Linked { through, computer } => return managed_target(*through).behind(computer),
        Dial::Ws(ws) => {
            let mut target = Target::ws(ws.url);
            target.token = ws.token;
            target.tls_server_name = ws.tls_server_name;
            target.client_identity = ws.identity.unwrap_or(phux_dial::TlsClientIdentity::None);
            (target, ws.trust)
        }
        Dial::Iroh(iroh) => {
            let ca = match iroh.inner.trust {
                CertTrust::Authority { ca } => Some(ca),
                _ => None,
            };
            let mut target = Target::iroh(iroh.endpoint_id.to_string(), ca);
            target.token = iroh.token.map(hex::encode);
            target.client_identity = iroh.inner.identity;
            return target;
        }
        Dial::Quic(quic) => {
            let mut target = Target::quic(quic.addr.to_string());
            target.token = quic.token.map(hex::encode);
            target.client_identity = quic.identity.unwrap_or(phux_dial::TlsClientIdentity::None);
            if let Some(inner) = quic.inner {
                // Only a relayed dial carries its server name forward: the
                // runtime reads any TLS server name as a relay route,
                // so a direct dial's endpoint-derived default
                // (`localhost`, the host) must stay unset and be re-derived.
                target.tls_server_name = Some(quic.server_name);
                target.authority.route = Some(inner.server_name);
                target.client_identity = inner.identity;
                if let CertTrust::Authority { ca } = inner.trust {
                    target.authority.ca = Some(ca);
                }
            }
            (target, quic.trust)
        }
    };
    match trust {
        CertTrust::SkipVerify => {}
        CertTrust::Pinned(leaf) => target.cert_fingerprint = Some(leaf),
        CertTrust::Authority { ca } => {
            target.authority = AuthorityPin {
                ca: Some(ca),
                ..target.authority
            };
        }
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_client::attach::{QuicDial, WsDial};
    use phux_client_runtime::runtime::Transport;
    use phux_dial::TlsClientIdentity;

    #[test]
    fn managed_target_preserves_local_path_and_remote_credentials() {
        assert_eq!(
            managed_target(Dial::uds(std::path::Path::new("/tmp/private.sock"))),
            Target::uds("/tmp/private.sock")
        );
        for trust in [
            CertTrust::SkipVerify,
            CertTrust::Pinned("leaf".into()),
            CertTrust::Authority { ca: "ca".into() },
        ] {
            let target = managed_target(Dial::Ws(WsDial {
                url: "wss://host:8787".into(),
                token: Some("abcd".into()),
                trust: trust.clone(),
                tls_server_name: Some("sni".into()),
                identity: Some(TlsClientIdentity::None),
            }));
            assert_eq!(target.transport, Transport::Ws("wss://host:8787".into()));
            assert_eq!(target.token.as_deref(), Some("abcd"));
            assert_eq!(target.tls_server_name.as_deref(), Some("sni"));
            match trust {
                CertTrust::SkipVerify => assert!(target.cert_fingerprint.is_none()),
                CertTrust::Pinned(_) => {
                    assert_eq!(target.cert_fingerprint.as_deref(), Some("leaf"));
                }
                CertTrust::Authority { .. } => {
                    assert_eq!(target.authority.ca.as_deref(), Some("ca"));
                }
            }
        }
        let target = managed_target(Dial::Quic(QuicDial {
            addr: "127.0.0.1:8788".parse().unwrap(),
            alternates: Vec::new(),
            server_name: "relay".into(),
            token: Some(vec![0, 15, 255]),
            trust: CertTrust::Pinned("relay-leaf".into()),
            identity: Some(TlsClientIdentity::None),
            inner: Some(phux_dial::quic::InnerTls {
                trust: CertTrust::Authority {
                    ca: "server-ca".into(),
                },
                identity: TlsClientIdentity::None,
                server_name: "server-route".into(),
            }),
        }));
        assert_eq!(target.transport, Transport::Quic("127.0.0.1:8788".into()));
        assert_eq!(target.token.as_deref(), Some("000fff"));
        assert_eq!(target.cert_fingerprint.as_deref(), Some("relay-leaf"));
        assert_eq!(target.authority.ca.as_deref(), Some("server-ca"));
        assert_eq!(target.authority.route.as_deref(), Some("server-route"));
        assert_eq!(target.tls_server_name.as_deref(), Some("relay"));
    }

    /// A direct QUIC dial must not come back as a relay route: the runtime
    /// reads any TLS server name as one and would refuse the plan
    /// for want of a CA pin.
    #[test]
    fn managed_target_keeps_a_direct_quic_dial_direct() {
        let target = managed_target(Dial::Quic(QuicDial {
            addr: "127.0.0.1:8788".parse().unwrap(),
            alternates: Vec::new(),
            server_name: "localhost".into(),
            token: Some(vec![0, 15, 255]),
            trust: CertTrust::SkipVerify,
            identity: Some(TlsClientIdentity::None),
            inner: None,
        }));
        assert_eq!(target.tls_server_name, None);
        assert_eq!(target.authority.route, None);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let plan = rt.block_on(target.plan()).unwrap();
        let Dial::Quic(quic) = plan else {
            panic!("a quic target plans a quic dial");
        };
        assert!(quic.inner.is_none());
        assert_eq!(quic.server_name, "localhost");
    }
}
